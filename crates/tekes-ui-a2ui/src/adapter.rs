//! [`A2uiAdapter`]: normalizes A2UI v1.0 wire messages into `#571` [`DynamicSurfaceMutation`]
//! and encodes outbound [`DynamicOutboundEvent`] frames back into official v1.0 JSON envelopes.
//!
//! Guarantees:
//! - Strict `(SessionId, surface_id)` and `SurfaceGeneration` isolation.
//! - Side-effect-free `decode()`; tracked permissions, catalog bindings, and buffered
//!   streaming specs commit **only** after `#571 DynamicRuntime` succeeds.
//! - Schema-faithful component required-property, type, enum-variant, and function-arg validation.
//! - Safe per-session streaming forward-reference buffering with immediate cycle/duplicate/depth/hierarchy checks.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use tekes_ui_dynamic::{
    ActionSpec, CallId, CallerScope, CatalogId, CheckSpec, ChildrenSpec, DataOp, DynamicNodeSpec,
    DynamicOutboundEvent, DynamicRuntime, DynamicSurfaceMutation, DynamicValue, EvalExpr, NodeKey,
    ProtocolAdapter, RecordingSink, RuntimeError, RuntimeErrorKind, SessionId, SurfaceGeneration,
};

use crate::capabilities::{
    ArgSchemaMeta, CatalogMetadata, PropSchema, dynamic_to_json, json_to_dynamic,
    parse_metadata_extensions, renderer_data_model_for_session,
};
use crate::error::{A2uiError, A2uiErrorCode};
use crate::functions::validate_inline_calls;
use crate::identifiers::{
    is_single_at_reserved_key, unescape_literal_object, validate_component_id,
};
use crate::protocol::{
    A2uiActionPayload, A2uiCallAgentFunctionPayload, A2uiFunctionResponsePayload,
    A2uiInboundMessage, A2uiOutboundMessage, A2uiValidationMode, parse_inbound_json,
};
use crate::url_policy::{UrlBlockedDiagnostic, validate_media_url};
use crate::{A2uiConfig, BASIC_CORE_V2_CATALOG_ID};
use tekes_ui_dynamic::{DataPath, DataStore, EvalScope};

fn supports_extended_layout(id: &str) -> bool {
    matches!(
        id,
        BASIC_CORE_V2_CATALOG_ID | crate::BASIC_CORE_V3_CATALOG_ID
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Binding,
    Action,
    Agent { max_depth: usize },
}

impl Origin {
    fn is_agent(self) -> bool {
        matches!(self, Self::Agent { .. })
    }
}

/// Private context key carrying an evaluated `action.event.userMessage` through `#571`.
const INTERNAL_USER_MESSAGE_KEY: &str = "\u{0}a2ui_user_message";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A2uiDiagnosticSeverity {
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A2uiDiagnostic {
    pub severity: A2uiDiagnosticSeverity,
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug)]
struct TrackedSurface {
    generation: SurfaceGeneration,
    default_catalog: Option<CatalogId>,
    send_data_model: bool,
    metadata_extensions: BTreeMap<String, Value>,
    action_extensions: BTreeMap<String, Value>,
    component_types: BTreeMap<String, (CatalogId, String)>,
    buffered_specs: BTreeMap<NodeKey, DynamicNodeSpec>,
}

/// Stateful A2UI v1.0 protocol adapter implementing [`ProtocolAdapter`] over [`DynamicRuntime`].
///
/// Once [`Self::process_json`] tracks its first surface, encoding surface-bound
/// events requires a matching live session, surface and generation, even after
/// all surfaces have been deleted. Use a separate adapter for independent
/// [`ProtocolAdapter::decode`] or [`DynamicRuntime::apply_with_adapter`] workflows.
#[derive(Clone, Debug)]
pub struct A2uiAdapter {
    config: A2uiConfig,
    catalogs: BTreeMap<String, CatalogMetadata>,
    surfaces: BTreeMap<(SessionId, String), TrackedSurface>,
    has_tracked_surfaces: bool,
    diagnostics: Vec<A2uiDiagnostic>,
    blocked_urls: Vec<UrlBlockedDiagnostic>,
}

impl A2uiAdapter {
    pub fn new(config: A2uiConfig) -> Self {
        Self {
            config,
            catalogs: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            has_tracked_surfaces: false,
            diagnostics: Vec::new(),
            blocked_urls: Vec::new(),
        }
    }

    pub fn config(&self) -> &A2uiConfig {
        &self.config
    }

    pub fn diagnostics(&self) -> &[A2uiDiagnostic] {
        &self.diagnostics
    }

    pub fn blocked_urls(&self) -> &[UrlBlockedDiagnostic] {
        &self.blocked_urls
    }

    /// Extensions recorded on a specific session's live surface.
    pub fn surface_extensions_for_session(
        &self,
        session_id: &SessionId,
        surface_id: &str,
    ) -> Option<&BTreeMap<String, Value>> {
        self.surfaces
            .get(&(session_id.clone(), surface_id.to_owned()))
            .map(|s| &s.metadata_extensions)
    }

    /// Set renderer-owned metadata for actions from one live surface generation.
    /// Passing an empty map removes the metadata. Agent extensions are never copied here.
    pub fn set_action_extensions(
        &mut self,
        surface: &tekes_ui_dynamic::SurfaceInstanceKey,
        extensions: BTreeMap<String, Value>,
    ) -> Result<(), A2uiError> {
        for key in extensions.keys() {
            crate::validate_extension_key(
                key,
                &surface.surface_id,
                &crate::capabilities::pointer_child("/action/metadata/extensions", key),
            )?;
        }
        let tracked = self
            .surfaces
            .get_mut(&(surface.session_id.clone(), surface.surface_id.clone()))
            .filter(|s| s.generation == surface.generation)
            .ok_or_else(|| {
                A2uiError::generic_surface(
                    A2uiErrorCode::IntegrityError,
                    &surface.surface_id,
                    "unknown or stale action metadata target",
                )
            })?;
        tracked.action_extensions = extensions;
        Ok(())
    }

    /// Compatibility accessor returning extensions only if unambiguously present in one session.
    pub fn surface_extensions(&self, surface_id: &str) -> Option<&BTreeMap<String, Value>> {
        let mut iter = self
            .surfaces
            .iter()
            .filter(|((_, sid), _)| sid == surface_id);
        let first = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        Some(&first.1.metadata_extensions)
    }

    /// Register a validated v1.0 catalog metadata descriptor (no network fetching).
    pub fn register_catalog_metadata(&mut self, meta: CatalogMetadata) -> Result<(), A2uiError> {
        if meta.protocol_version != crate::A2UI_PROTOCOL_VERSION {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                format!(
                    "catalog '{}' has protocolVersion '{}' (expected '1.0')",
                    meta.catalog_id, meta.protocol_version
                ),
            ));
        }
        self.catalogs.insert(meta.catalog_id.clone(), meta);
        Ok(())
    }

    /// Export `a2uiRendererDataModel` strictly for `sendDataModel: true` surfaces owned by
    /// `session_id` whose recorded `SurfaceGeneration` matches the live runtime instance.
    pub fn renderer_data_model_json(
        &self,
        runtime: &DynamicRuntime,
        session_id: &SessionId,
    ) -> Value {
        let mut send_map = BTreeMap::new();
        for ((sess, surface_id), tracked) in &self.surfaces {
            if sess == session_id && tracked.send_data_model {
                send_map.insert(surface_id.clone(), tracked.generation);
            }
        }
        serde_json::to_value(renderer_data_model_for_session(
            runtime, session_id, &send_map,
        ))
        .unwrap_or(Value::Null)
    }

    /// Full end-to-end JSON processing path:
    /// parse → validate/normalize on staged state → apply to `#571 DynamicRuntime` →
    /// commit tracked session/generation metadata ONLY on success → encode outbound frames.
    pub fn process_json(
        &mut self,
        runtime: &mut DynamicRuntime,
        session_id: &SessionId,
        raw_json: &str,
    ) -> Vec<String> {
        let mut staged_diags = Vec::new();
        let mut staged_blocked = Vec::new();

        let (mutation, post_commit) = match self.prepare_message(
            Some(runtime),
            Some(session_id),
            raw_json,
            &mut staged_diags,
            &mut staged_blocked,
        ) {
            Ok(res) => res,
            Err(err) => {
                self.diagnostics.push(A2uiDiagnostic {
                    severity: A2uiDiagnosticSeverity::Error,
                    code: err.code().as_str().to_owned(),
                    message: err.message().to_owned(),
                });
                self.blocked_urls.extend(staged_blocked);
                return vec![err.to_outbound_json().to_string()];
            }
        };

        let mut sink = RecordingSink::default();
        if let Err(rt_err) = runtime.apply_mutation_with_expr_limit(
            session_id,
            mutation,
            self.config.max_expr_depth,
            &mut sink,
        ) {
            let err = A2uiError::from_runtime_error(&rt_err, "");
            self.diagnostics.push(A2uiDiagnostic {
                severity: A2uiDiagnosticSeverity::Error,
                code: err.code().as_str().to_owned(),
                message: err.message().to_owned(),
            });
            return vec![err.to_outbound_json().to_string()];
        }

        // Runtime mutation succeeded: commit tracked surface state bound to live generation.
        match post_commit {
            SurfaceCommitAction::None => {}
            SurfaceCommitAction::Upsert {
                surface_id,
                mut tracked,
            } => {
                if let Some(instance) = runtime.surface_instance(session_id, &surface_id) {
                    tracked.generation = instance.generation;
                    self.has_tracked_surfaces = true;
                    self.surfaces
                        .insert((session_id.clone(), surface_id), tracked);
                }
            }
            SurfaceCommitAction::Delete { surface_id } => {
                self.surfaces.remove(&(session_id.clone(), surface_id));
            }
        }
        self.diagnostics.extend(staged_diags);
        self.blocked_urls.extend(staged_blocked);

        let mut out = Vec::with_capacity(sink.events.len());
        for ev in sink.events {
            match self.encode_for_session(Some(session_id), ev) {
                Ok(frame) => out.push(frame),
                Err(err) => out.push(err.to_outbound_json().to_string()),
            }
        }
        out
    }

    /// Dispatch a real `ContentEvent` through `#571` and encode outbound A2UI v1.0 JSON frames.
    pub fn dispatch_event_json(
        &mut self,
        runtime: &mut DynamicRuntime,
        session_id: &SessionId,
        surface_id: &str,
        event: &tekes_ui_controls::composition::ContentEvent,
    ) -> Vec<String> {
        let mut sink = RecordingSink::default();
        if let Err(rt_err) = runtime.dispatch_event(session_id, surface_id, event, &mut sink) {
            let err = A2uiError::from_runtime_error(&rt_err, surface_id);
            return vec![err.to_outbound_json().to_string()];
        }
        let mut out = Vec::with_capacity(sink.events.len());
        for ev in sink.events {
            match self.encode_for_session(Some(session_id), ev) {
                Ok(frame) => out.push(frame),
                Err(err) => out.push(err.to_outbound_json().to_string()),
            }
        }
        out
    }

    /// Synchronize a surface after its `ContentHost` was borrowed directly by `AppHost`
    /// and encode any resulting outbound A2UI v1.0 JSON frames.
    pub fn sync_borrowed_host_json(
        &mut self,
        runtime: &mut DynamicRuntime,
        session_id: &SessionId,
        surface_id: &str,
        was_composing: &BTreeSet<tekes_ui_controls::composition::ComponentId>,
        flush_cancelled_composition: bool,
        extra_actions: Vec<tekes_ui_controls::composition::ContentActionRecord>,
    ) -> Vec<String> {
        let mut sink = RecordingSink::default();
        if let Err(rt_err) = runtime.sync_after_host_event(
            session_id,
            surface_id,
            was_composing,
            flush_cancelled_composition,
            extra_actions,
            &mut sink,
        ) {
            let err = A2uiError::from_runtime_error(&rt_err, surface_id);
            return vec![err.to_outbound_json().to_string()];
        }
        let mut out = Vec::with_capacity(sink.events.len());
        for ev in sink.events {
            match self.encode_for_session(Some(session_id), ev) {
                Ok(frame) => out.push(frame),
                Err(err) => out.push(err.to_outbound_json().to_string()),
            }
        }
        out
    }

    fn prepare_message(
        &self,
        runtime: Option<&mut DynamicRuntime>,
        session_id: Option<&SessionId>,
        inbound: &str,
        diags: &mut Vec<A2uiDiagnostic>,
        blocked: &mut Vec<UrlBlockedDiagnostic>,
    ) -> Result<(DynamicSurfaceMutation, SurfaceCommitAction), A2uiError> {
        let msg = parse_inbound_json(
            inbound,
            self.config.max_envelope_bytes,
            self.config.validation_mode,
        )?;
        let push_warnings = |warnings: Vec<String>, out: &mut Vec<A2uiDiagnostic>| {
            for w in warnings {
                out.push(A2uiDiagnostic {
                    severity: A2uiDiagnosticSeverity::Warning,
                    code: "RELAXED_IGNORED".to_owned(),
                    message: w,
                });
            }
        };

        match msg {
            A2uiInboundMessage::CreateSurface {
                surface_id,
                catalog_id,
                send_data_model,
                components,
                data_model,
                metadata,
                warnings,
            } => {
                push_warnings(warnings, diags);
                if let (Some(rt), Some(sess)) = (runtime.as_deref(), session_id)
                    && rt.surface_instance(sess, &surface_id).is_some()
                {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::IntegrityError,
                        &surface_id,
                        format!("surface '{surface_id}' is already active in session '{sess}'"),
                    ));
                }
                let default_catalog = match catalog_id {
                    Some(ref cid) => Some(self.resolve_catalog_strict(
                        Some(cid),
                        None,
                        &surface_id,
                        false,
                        None,
                    )?),
                    None => None,
                };
                let metadata_extensions = parse_metadata_extensions(
                    metadata.as_ref(),
                    &surface_id,
                    "/createSurface/metadata",
                )?;
                let mut staged = TrackedSurface {
                    generation: SurfaceGeneration(0),
                    default_catalog: default_catalog.clone(),
                    send_data_model,
                    metadata_extensions,
                    action_extensions: BTreeMap::new(),
                    component_types: BTreeMap::new(),
                    buffered_specs: BTreeMap::new(),
                };
                let initial_data = data_model.map(|map| {
                    let mut dm = BTreeMap::new();
                    for (k, v) in map {
                        dm.insert(k, json_to_dynamic(&v));
                    }
                    DynamicValue::Object(dm)
                });
                let initial_nodes = match components {
                    Some(ref list) => {
                        let new_specs = self.normalize_components(
                            &surface_id,
                            default_catalog.as_ref(),
                            list,
                            "/createSurface/components",
                            &mut staged,
                            diags,
                            blocked,
                        )?;
                        let max_nodes = runtime
                            .as_deref()
                            .map_or(1_000, |r| r.quota().max_nodes_per_surface);
                        self.merge_validate_and_project(
                            &surface_id,
                            &mut staged,
                            new_specs,
                            max_nodes,
                        )?
                    }
                    None => Vec::new(),
                };
                Ok((
                    DynamicSurfaceMutation::CreateSurface {
                        surface_id: surface_id.clone(),
                        default_catalog,
                        root_key: Some(NodeKey::from("root")),
                        initial_data,
                        initial_nodes,
                    },
                    SurfaceCommitAction::Upsert {
                        surface_id,
                        tracked: staged,
                    },
                ))
            }
            A2uiInboundMessage::UpdateComponents {
                surface_id,
                components,
                warnings,
            } => {
                push_warnings(warnings, diags);
                let live_instance = match (runtime.as_deref(), session_id) {
                    (Some(rt), Some(sess)) => {
                        let Some(inst) = rt.surface_instance(sess, &surface_id) else {
                            return Err(A2uiError::generic_surface(
                                A2uiErrorCode::IntegrityError,
                                &surface_id,
                                format!("unknown surface '{surface_id}' in session '{sess}'"),
                            ));
                        };
                        Some(inst.clone())
                    }
                    _ => None,
                };
                let mut staged = session_id
                    .and_then(|sess| self.surfaces.get(&(sess.clone(), surface_id.clone())))
                    .filter(|tracked| {
                        live_instance
                            .as_ref()
                            .is_none_or(|inst| inst.generation == tracked.generation)
                    })
                    .cloned()
                    .unwrap_or_else(|| TrackedSurface {
                        generation: live_instance
                            .as_ref()
                            .map_or(SurfaceGeneration(0), |i| i.generation),
                        default_catalog: None,
                        send_data_model: false,
                        metadata_extensions: BTreeMap::new(),
                        action_extensions: BTreeMap::new(),
                        component_types: BTreeMap::new(),
                        buffered_specs: BTreeMap::new(),
                    });
                let default_catalog = staged.default_catalog.clone();
                let new_specs = self.normalize_components(
                    &surface_id,
                    default_catalog.as_ref(),
                    &components,
                    "/updateComponents/components",
                    &mut staged,
                    diags,
                    blocked,
                )?;
                let max_nodes = runtime
                    .as_deref()
                    .map_or(1_000, |r| r.quota().max_nodes_per_surface);
                let projected = self.merge_validate_and_project(
                    &surface_id,
                    &mut staged,
                    new_specs,
                    max_nodes,
                )?;
                Ok((
                    DynamicSurfaceMutation::UpsertNodes {
                        surface_id: surface_id.clone(),
                        nodes: projected,
                    },
                    SurfaceCommitAction::Upsert {
                        surface_id,
                        tracked: staged,
                    },
                ))
            }
            A2uiInboundMessage::UpdateDataModel {
                surface_id,
                path,
                value,
                warnings,
            } => {
                push_warnings(warnings, diags);
                if let (Some(rt), Some(sess)) = (runtime.as_deref(), session_id) {
                    let live = rt.surface_instance(sess, &surface_id).ok_or_else(|| {
                        A2uiError::generic_surface(
                            A2uiErrorCode::IntegrityError,
                            &surface_id,
                            format!("unknown surface '{surface_id}' in session '{sess}'"),
                        )
                    })?;
                    // Renderer snapshots require an object for each exported surface.
                    // Null deletes the root and restores an empty object.
                    if !value.is_null()
                        && !value.is_object()
                        && tekes_ui_dynamic::AbsolutePath::parse(&path).is_ok_and(|p| p.is_root())
                        && self
                            .surfaces
                            .get(&(sess.clone(), surface_id.clone()))
                            .is_some_and(|tracked| {
                                tracked.generation == live.generation && tracked.send_data_model
                            })
                    {
                        return Err(A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            &surface_id,
                            "/updateDataModel/value",
                            "sendDataModel requires an object at the root or null to delete it",
                        ));
                    }
                }
                let op = if value.is_null() {
                    DataOp::Delete { path }
                } else {
                    DataOp::Set {
                        path,
                        value: json_to_dynamic(&value),
                    }
                };
                Ok((
                    DynamicSurfaceMutation::ApplyDataOps {
                        surface_id,
                        ops: vec![op],
                    },
                    SurfaceCommitAction::None,
                ))
            }
            A2uiInboundMessage::DeleteSurface {
                surface_id,
                warnings,
            } => {
                push_warnings(warnings, diags);
                Ok((
                    DynamicSurfaceMutation::DeleteSurface {
                        surface_id: surface_id.clone(),
                    },
                    SurfaceCommitAction::Delete { surface_id },
                ))
            }
            A2uiInboundMessage::CallRendererFunction {
                surface_id,
                function_call_id,
                call_function,
                warnings,
            } => {
                push_warnings(warnings, diags);
                let cf = call_function.as_object().ok_or_else(|| {
                    A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "callFunction must be an object",
                    )
                })?;
                let fn_name = cf.get("@call").and_then(Value::as_str).ok_or_else(|| {
                    A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "callFunction requires string '@call'",
                    )
                })?;
                if fn_name == "@index" {
                    return Err(A2uiError::function_response_error(
                        A2uiErrorCode::ExecutionError,
                        &function_call_id,
                        "@index cannot be invoked via callRendererFunction in root scope",
                    ));
                }
                if !cf.contains_key("catalogId") {
                    return Err(A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        &function_call_id,
                        "callRendererFunction.callFunction requires explicit 'catalogId'",
                    ));
                }
                let default_catalog = match (runtime.as_deref(), session_id, surface_id.as_ref()) {
                    (Some(rt), Some(session), Some(sid)) => {
                        let live = rt.surface_instance(session, sid).ok_or_else(|| {
                            A2uiError::function_response_error(
                                A2uiErrorCode::InvalidFunctionCall,
                                &function_call_id,
                                "unknown RPC surface",
                            )
                        })?;
                        self.surfaces
                            .get(&(session.clone(), sid.clone()))
                            .filter(|s| s.generation == live.generation)
                            .and_then(|s| s.default_catalog.as_ref())
                    }
                    _ => None,
                };
                // Preflight the whole tree before any sibling can invoke host code.
                let max_depth = runtime.as_deref().map_or(self.config.max_expr_depth, |rt| {
                    self.config.max_expr_depth.min(rt.quota().max_expr_depth)
                });
                let expr = self
                    .normalize_expr(
                        &call_function,
                        surface_id.as_deref().unwrap_or(""),
                        default_catalog,
                        "/callRendererFunction/callFunction",
                        Origin::Agent { max_depth },
                        0,
                        diags,
                    )
                    .map_err(|err| {
                        A2uiError::function_response_error(
                            if err.code() == A2uiErrorCode::RecursionLimitExceeded {
                                err.code()
                            } else {
                                A2uiErrorCode::InvalidFunctionCall
                            },
                            &function_call_id,
                            err.message(),
                        )
                    })?;
                let mut rpc = RpcContext {
                    runtime,
                    session: session_id,
                    surface: surface_id.as_deref(),
                    call_id: &function_call_id,
                };
                let mutation = rpc.prepare_call(expr, max_depth)?;
                Ok((mutation, SurfaceCommitAction::None))
            }
            A2uiInboundMessage::AgentFunctionResponse { response, warnings } => {
                push_warnings(warnings, diags);
                match response {
                    A2uiFunctionResponsePayload::Value {
                        function_call_id,
                        value,
                    } => Ok((
                        DynamicSurfaceMutation::ResolveRemoteCall {
                            call_id: CallId(function_call_id),
                            outcome: Ok(json_to_dynamic(&value)),
                        },
                        SurfaceCommitAction::None,
                    )),
                    A2uiFunctionResponsePayload::Error {
                        function_call_id,
                        code,
                        message,
                    } => {
                        let kind = if code == "UNKNOWN_FUNCTION" {
                            RuntimeErrorKind::UnknownFunction
                        } else {
                            RuntimeErrorKind::ExpressionFailed
                        };
                        Ok((
                            DynamicSurfaceMutation::ResolveRemoteCall {
                                call_id: CallId(function_call_id.clone()),
                                outcome: Err(RuntimeError::new(kind, format!("{code}: {message}"))
                                    .with_call_id(function_call_id)),
                            },
                            SurfaceCommitAction::None,
                        ))
                    }
                }
            }
        }
    }

    fn resolve_catalog_strict(
        &self,
        explicit: Option<&str>,
        surface_default: Option<&CatalogId>,
        surface_id: &str,
        is_expr_level: bool,
        call_id: Option<&str>,
    ) -> Result<CatalogId, A2uiError> {
        let id = explicit
            .or_else(|| surface_default.map(|c| c.0.as_str()))
            .ok_or_else(|| {
                let code = if is_expr_level {
                    A2uiErrorCode::CatalogError
                } else {
                    A2uiErrorCode::CatalogNotFound
                };
                match call_id {
                    Some(cid) => A2uiError::function_response_error(
                        A2uiErrorCode::InvalidFunctionCall,
                        cid,
                        "missing explicit catalogId and surface default catalogId",
                    ),
                    None => A2uiError::generic_surface(
                        code,
                        surface_id,
                        "missing explicit catalogId and surface default catalogId (no fallback to supportedCatalogIds)",
                    ),
                }
            })?;
        if (supports_extended_layout(id)
            || id == crate::MEDIA_CATALOG_ID
            || id == crate::SECURE_INPUT_CATALOG_ID
            || id == crate::ICON_PATH_CATALOG_ID
            || !self.catalogs.is_empty())
            && !self.catalogs.contains_key(id)
        {
            return Err(match call_id {
                Some(cid) => A2uiError::function_response_error(
                    A2uiErrorCode::InvalidFunctionCall,
                    cid,
                    format!("catalog '{id}' is not registered"),
                ),
                None => A2uiError::generic_surface(
                    if is_expr_level {
                        A2uiErrorCode::CatalogError
                    } else {
                        A2uiErrorCode::CatalogNotFound
                    },
                    surface_id,
                    format!("catalog '{id}' is not registered"),
                ),
            });
        }
        Ok(CatalogId(id.to_owned()))
    }

    #[allow(clippy::too_many_arguments)]
    fn normalize_components(
        &self,
        surface_id: &str,
        default_catalog: Option<&CatalogId>,
        raw_components: &[Value],
        base_pointer: &str,
        staged: &mut TrackedSurface,
        diags: &mut Vec<A2uiDiagnostic>,
        blocked: &mut Vec<UrlBlockedDiagnostic>,
    ) -> Result<Vec<DynamicNodeSpec>, A2uiError> {
        let mut nodes = Vec::with_capacity(raw_components.len());
        let mut new_types: BTreeMap<String, (CatalogId, String)> = BTreeMap::new();

        for (idx, item) in raw_components.iter().enumerate() {
            let ptr = format!("{base_pointer}/{idx}");
            let obj = item.as_object().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    &ptr,
                    "component entry must be a JSON object",
                )
            })?;

            for legacy in [
                "checks",
                "accessibility",
                "catalogId",
                "metadata",
                "usageHint",
            ] {
                if obj.contains_key(legacy) {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/{legacy}"),
                        format!("deprecated pre-v1.0 component key '{legacy}' is disallowed"),
                    ));
                }
            }

            let id = obj.get("id").and_then(Value::as_str).ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{ptr}/id"),
                    "component requires string 'id'",
                )
            })?;
            validate_component_id(id, surface_id, &format!("{ptr}/id"))?;

            let comp_type = obj
                .get("component")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/component"),
                        "component requires string 'component'",
                    )
                })?;
            if comp_type == "Surface" {
                return Err(A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{ptr}/component"),
                    "reserved component name 'Surface' cannot be declared in components list",
                ));
            }
            let explicit_cat = match obj.get("@catalogId") {
                None => None,
                Some(Value::String(s)) => Some(s.as_str()),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/@catalogId"),
                        "@catalogId must be a string",
                    ));
                }
            };
            let resolved_cat = self.resolve_catalog_strict(
                explicit_cat,
                default_catalog,
                surface_id,
                false,
                None,
            )?;

            // Never let a remote replacement turn a local secret owner into
            // an ordinary bound editor (or acquire an existing ordinary draft).
            let secure = resolved_cat.0 == crate::SECURE_INPUT_CATALOG_ID;
            if let Some((previous, _)) = staged.component_types.get(id)
                && secure != (previous.0 == crate::SECURE_INPUT_CATALOG_ID)
            {
                return Err(A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    &ptr,
                    "cannot change the security domain of an existing field",
                ));
            }
            if secure {
                if obj.get("value").and_then(Value::as_str) != Some("") {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/value"),
                        "secure input only permits an empty initial value without a binding",
                    ));
                }
                if comp_type != "TextField"
                    || obj.get("variant").and_then(Value::as_str) != Some("obscured")
                    || obj.keys().any(|key| {
                        !matches!(
                            key.as_str(),
                            "component"
                                | "id"
                                | "@catalogId"
                                | "variant"
                                | "value"
                                | "label"
                                | "@accessibility"
                                | "@metadata"
                        )
                    })
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        &ptr,
                        "secure input requires an obscured local field without actions or checks",
                    ));
                }
            }

            let comp_meta = self
                .catalogs
                .get(&resolved_cat.0)
                .and_then(|c| c.components.get(comp_type));
            if self.catalogs.contains_key(&resolved_cat.0) && comp_meta.is_none() {
                return Err(A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{ptr}/component"),
                    format!("component '{comp_type}' is not declared in catalog '{resolved_cat}'"),
                ));
            }

            if let Some(meta) = comp_meta {
                for req in &meta.required_props {
                    if !obj.contains_key(req) {
                        return Err(A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            format!("{ptr}/{req}"),
                            format!("component '{comp_type}' missing required property '{req}'"),
                        ));
                    }
                }
            }

            // Full component replacement: @metadata comes strictly from this definition.
            let opaque_metadata = match obj.get("@metadata") {
                None => BTreeMap::new(),
                Some(meta_val) => {
                    let ext = parse_metadata_extensions(
                        Some(meta_val),
                        surface_id,
                        &format!("{ptr}/@metadata"),
                    )?;
                    ext.into_iter()
                        .map(|(k, v)| (k, crate::capabilities::json_to_metadata(v)))
                        .collect()
                }
            };

            let mut spec = DynamicNodeSpec::new(id, comp_type);
            spec.catalog_id = Some(resolved_cat.clone());
            spec.opaque_metadata = opaque_metadata;

            if let Some(a11y_val) = obj.get("@accessibility") {
                let a11y = a11y_val.as_object().ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/@accessibility"),
                        "@accessibility must be an object",
                    )
                })?;
                for (k, v) in a11y {
                    let ap = format!("{ptr}/@accessibility/{k}");
                    match k.as_str() {
                        "label" => {
                            validate_prop_value(
                                &PropSchema::DynamicString,
                                v,
                                surface_id,
                                &ap,
                                false,
                            )?;
                            spec.accessibility.label = Some(self.normalize_expr(
                                v,
                                surface_id,
                                default_catalog,
                                &ap,
                                Origin::Binding,
                                0,
                                diags,
                            )?);
                        }
                        "description" => {
                            validate_prop_value(
                                &PropSchema::DynamicString,
                                v,
                                surface_id,
                                &ap,
                                false,
                            )?;
                            spec.accessibility.description = Some(self.normalize_expr(
                                v,
                                surface_id,
                                default_catalog,
                                &ap,
                                Origin::Binding,
                                0,
                                diags,
                            )?);
                        }
                        "hidden" => {
                            validate_prop_value(
                                &PropSchema::DynamicBoolean,
                                v,
                                surface_id,
                                &ap,
                                false,
                            )?;
                            spec.accessibility.hidden = Some(self.normalize_expr(
                                v,
                                surface_id,
                                default_catalog,
                                &ap,
                                Origin::Binding,
                                0,
                                diags,
                            )?);
                        }
                        "live" => {
                            use tekes_ui_controls::composition::ContentLiveRegion;
                            spec.accessibility.live = Some(match v.as_str() {
                                Some("off") => ContentLiveRegion::Off,
                                Some("polite") => ContentLiveRegion::Polite,
                                Some("assertive") => ContentLiveRegion::Assertive,
                                _ => {
                                    return Err(A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        &ap,
                                        "invalid @accessibility.live value",
                                    ));
                                }
                            });
                        }
                        other => {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &ap,
                                format!("unexpected @accessibility property '{other}'"),
                            ));
                        }
                    }
                }
            }

            if let Some(checks_val) = obj.get("@checks") {
                if let Some(meta) = comp_meta
                    && !meta.supports_checks
                    && self.config.validation_mode == A2uiValidationMode::Strict
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/@checks"),
                        format!("component '{comp_type}' does not support @checks"),
                    ));
                }
                let arr = checks_val.as_array().ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{ptr}/@checks"),
                        "@checks must be an array",
                    )
                })?;
                for (cidx, cval) in arr.iter().enumerate() {
                    let cptr = format!("{ptr}/@checks/{cidx}");
                    let cobj = cval.as_object().ok_or_else(|| {
                        A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            &cptr,
                            "check rule must be an object",
                        )
                    })?;
                    let cond = cobj.get("condition").ok_or_else(|| {
                        A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            format!("{cptr}/condition"),
                            "check rule requires 'condition'",
                        )
                    })?;
                    self.check_fields(cobj, &["condition", "message"], surface_id, &cptr, diags)?;
                    if !is_dynamic_binding_or_call(cond)
                        || cobj.get("message").is_some_and(|v| !v.is_string())
                    {
                        return Err(A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            &cptr,
                            "check requires a binding or function and an optional string message",
                        ));
                    }
                    let condition = self.normalize_expr(
                        cond,
                        surface_id,
                        default_catalog,
                        &format!("{cptr}/condition"),
                        Origin::Binding,
                        0,
                        diags,
                    )?;
                    let message = cobj
                        .get("message")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    spec.checks.push(CheckSpec { condition, message });
                }
            }

            let mut modal_trigger: Option<NodeKey> = None;
            let mut modal_content: Option<NodeKey> = None;

            for (key, val) in obj {
                if matches!(
                    key.as_str(),
                    "id" | "component" | "@catalogId" | "@accessibility" | "@metadata" | "@checks"
                ) {
                    continue;
                }
                if is_single_at_reserved_key(key) {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::InvalidReservedKey,
                        surface_id,
                        format!("unknown reserved directive key '{key}' at '{ptr}'"),
                    ));
                }
                let p_ptr = format!("{ptr}/{key}");
                if let Some(meta) = comp_meta {
                    match meta.prop_schemas.get(key) {
                        Some(schema) => {
                            validate_prop_value(
                                schema,
                                val,
                                surface_id,
                                &p_ptr,
                                self.config.allow_svg_path,
                            )?;
                        }
                        None => match self.config.validation_mode {
                            A2uiValidationMode::Strict => {
                                return Err(A2uiError::validation(
                                    A2uiErrorCode::ValidationFailed,
                                    surface_id,
                                    &p_ptr,
                                    format!("unknown property '{key}' on component '{comp_type}'"),
                                ));
                            }
                            A2uiValidationMode::Relaxed => {
                                diags.push(A2uiDiagnostic {
                                    severity: A2uiDiagnosticSeverity::Warning,
                                    code: "RELAXED_IGNORED".to_owned(),
                                    message: format!(
                                        "dropped unknown property '{p_ptr}' on '{comp_type}'"
                                    ),
                                });
                                continue;
                            }
                        },
                    }
                }

                if matches!(
                    key.as_str(),
                    "__flex_index"
                        | "__flex_weights"
                        | "__template_weight"
                        | "__cross_axis_align"
                        | "__date_time_bound"
                ) {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        &p_ptr,
                        "internal layout metadata cannot be supplied by the agent",
                    ));
                }
                match key.as_str() {
                    "child" => {
                        let cid = val.as_str().ok_or_else(|| {
                            A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "'child' must be a ComponentId string",
                            )
                        })?;
                        validate_component_id(cid, surface_id, &p_ptr)?;
                        spec.single_child = Some(NodeKey::from(cid));
                    }
                    "trigger" if comp_type == "Modal" => {
                        let cid = val.as_str().ok_or_else(|| {
                            A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "Modal.trigger must be a ComponentId string",
                            )
                        })?;
                        validate_component_id(cid, surface_id, &p_ptr)?;
                        modal_trigger = Some(NodeKey::from(cid));
                    }
                    "content" if comp_type == "Modal" => {
                        let cid = val.as_str().ok_or_else(|| {
                            A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "Modal.content must be a ComponentId string",
                            )
                        })?;
                        validate_component_id(cid, surface_id, &p_ptr)?;
                        modal_content = Some(NodeKey::from(cid));
                    }
                    "tabs" if comp_type == "Tabs" => {
                        let arr = val.as_array().ok_or_else(|| {
                            A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "Tabs.tabs must be a non-empty array",
                            )
                        })?;
                        let mut tab_children = Vec::with_capacity(arr.len());
                        for (tidx, tval) in arr.iter().enumerate() {
                            let tobj = tval.as_object().ok_or_else(|| {
                                A2uiError::validation(
                                    A2uiErrorCode::ValidationFailed,
                                    surface_id,
                                    format!("{p_ptr}/{tidx}"),
                                    "tab entry must be an object",
                                )
                            })?;
                            let title_val = tobj.get("title").ok_or_else(|| {
                                A2uiError::validation(
                                    A2uiErrorCode::ValidationFailed,
                                    surface_id,
                                    format!("{p_ptr}/{tidx}/title"),
                                    "tab entry missing 'title'",
                                )
                            })?;
                            let child_id =
                                tobj.get("child").and_then(Value::as_str).ok_or_else(|| {
                                    A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        format!("{p_ptr}/{tidx}/child"),
                                        "tab entry missing string 'child'",
                                    )
                                })?;
                            validate_component_id(
                                child_id,
                                surface_id,
                                &format!("{p_ptr}/{tidx}/child"),
                            )?;
                            let title_expr = self.normalize_expr(
                                title_val,
                                surface_id,
                                default_catalog,
                                &format!("{p_ptr}/{tidx}/title"),
                                Origin::Binding,
                                0,
                                diags,
                            )?;
                            spec.props.insert(format!("__tab_title_{tidx}"), title_expr);
                            tab_children.push(NodeKey::from(child_id));
                        }
                        spec.props.insert(
                            "__tab_count".to_owned(),
                            EvalExpr::Literal(DynamicValue::Number(tab_children.len() as f64)),
                        );
                        spec.children = Some(ChildrenSpec::Static(tab_children));
                    }
                    "children" => {
                        if let Some(arr) = val.as_array() {
                            let mut ids = Vec::with_capacity(arr.len());
                            let mut seen = BTreeSet::new();
                            for (i, cv) in arr.iter().enumerate() {
                                let cid = cv.as_str().ok_or_else(|| {
                                    A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        format!("{p_ptr}/{i}"),
                                        "children item must be a ComponentId string",
                                    )
                                })?;
                                validate_component_id(cid, surface_id, &format!("{p_ptr}/{i}"))?;
                                if !seen.insert(cid) {
                                    return Err(A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        format!("{p_ptr}/{i}"),
                                        format!("duplicate child '{cid}' inside component '{id}'"),
                                    ));
                                }
                                ids.push(NodeKey::from(cid));
                            }
                            spec.children = Some(ChildrenSpec::Static(ids));
                        } else if let Some(tpl) = val.as_object() {
                            let tpl_id = tpl
                                .get("componentId")
                                .and_then(Value::as_str)
                                .ok_or_else(|| {
                                    A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        format!("{p_ptr}/componentId"),
                                        "template ChildList requires 'componentId'",
                                    )
                                })?;
                            let tpl_path =
                                tpl.get("path").and_then(Value::as_str).ok_or_else(|| {
                                    A2uiError::validation(
                                        A2uiErrorCode::ValidationFailed,
                                        surface_id,
                                        format!("{p_ptr}/path"),
                                        "template ChildList requires string 'path'",
                                    )
                                })?;
                            validate_component_id(
                                tpl_id,
                                surface_id,
                                &format!("{p_ptr}/componentId"),
                            )?;
                            spec.children = Some(ChildrenSpec::Template {
                                template_node: NodeKey::from(tpl_id),
                                data_path: tpl_path.to_owned(),
                                stable_key_field: None,
                            });
                        } else {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "'children' must be an array of IDs or a template object",
                            ));
                        }
                    }
                    "action" => {
                        spec.action = Some(self.normalize_action(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            diags,
                        )?);
                    }
                    "value"
                        if matches!(
                            comp_type,
                            "TextField" | "CheckBox" | "Slider" | "ChoicePicker" | "DateTimeInput"
                        ) =>
                    {
                        if let Some(m) = val.as_object()
                            && m.len() == 1
                            && let Some(Value::String(path_str)) = m.get("@path")
                        {
                            spec.two_way_binding = Some(path_str.clone());
                            if comp_type == "DateTimeInput" {
                                spec.props.insert(
                                    "__date_time_bound".into(),
                                    EvalExpr::Literal(DynamicValue::Bool(true)),
                                );
                            }
                        }
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                    "url" | "posterUrl"
                        if matches!(comp_type, "Image" | "Video" | "AudioPlayer") =>
                    {
                        if let Some(raw_url) = val.as_str()
                            && let Err(diag) = validate_media_url(raw_url)
                        {
                            diags.push(A2uiDiagnostic {
                                severity: A2uiDiagnosticSeverity::Warning,
                                code: diag.code.to_owned(),
                                message: format!(
                                    "blocked media URL ({}, scheme={})",
                                    diag.reason, diag.redacted_scheme
                                ),
                            });
                            blocked.push(diag);
                            spec.props
                                .insert(key.clone(), EvalExpr::Literal(DynamicValue::Null));
                            continue;
                        }
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                    "justify" if matches!(comp_type, "Row" | "Column") => {
                        if let Some(j) = val.as_str()
                            && !(matches!(j, "start" | "center" | "end" | "spaceBetween")
                                || supports_extended_layout(&resolved_cat.0)
                                    && matches!(j, "spaceAround" | "spaceEvenly" | "stretch"))
                        {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                format!(
                                    "unsupported {comp_type}.justify '{j}' in '{resolved_cat}'"
                                ),
                            ));
                        }
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                    "align" if matches!(comp_type, "Row" | "Column" | "List") => {
                        if let Some(a) = val.as_str()
                            && !matches!(a, "start" | "center" | "end" | "stretch")
                        {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                format!("unsupported {comp_type}.align '{a}' in '{resolved_cat}'"),
                            ));
                        }
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                    "weight" => {
                        if id == "root" && supports_extended_layout(&resolved_cat.0) {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "weight requires a Row or Column parent",
                            ));
                        }
                        if let Some(w) = val.as_f64() {
                            if !w.is_finite() || w <= 0.0 {
                                return Err(A2uiError::validation(
                                    A2uiErrorCode::ValidationFailed,
                                    surface_id,
                                    &p_ptr,
                                    "component 'weight' must be a finite positive number",
                                ));
                            }
                        } else {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                surface_id,
                                &p_ptr,
                                "component 'weight' must be a finite positive number",
                            ));
                        }
                        spec.props.insert(
                            key.clone(),
                            EvalExpr::Literal(DynamicValue::Number(val.as_f64().unwrap())),
                        );
                    }
                    "name" if comp_type == "Icon" => {
                        let approved_catalog = resolved_cat.0 == crate::ICON_PATH_CATALOG_ID;
                        if approved_catalog || val.get("svgPath").is_some() {
                            if !approved_catalog
                                || !self.config.allow_svg_path
                                || !crate::icon_path::accepts_literal(
                                    self.catalogs.get(&resolved_cat.0),
                                    val,
                                )
                            {
                                return Err(A2uiError::validation(
                                    A2uiErrorCode::ValidationFailed,
                                    surface_id,
                                    format!("{p_ptr}/svgPath"),
                                    "Icon path not approved for this catalog",
                                ));
                            }
                            spec.props
                                .insert(key.clone(), EvalExpr::Literal(json_to_dynamic(val)));
                            continue;
                        }
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                    _ => {
                        let expr = self.normalize_expr(
                            val,
                            surface_id,
                            default_catalog,
                            &p_ptr,
                            Origin::Binding,
                            0,
                            diags,
                        )?;
                        spec.props.insert(key.clone(), expr);
                    }
                }
            }

            if comp_type == "Modal"
                && let (Some(trigger), Some(content)) = (modal_trigger, modal_content)
            {
                spec.children = Some(ChildrenSpec::Static(vec![trigger, content]));
            }

            if id == "root" && comp_type == "Text" {
                for (prop_name, expr) in &spec.props {
                    if matches!(
                        expr,
                        EvalExpr::CollectionIndex { .. }
                            | EvalExpr::CollectionIndexWithOffset { .. }
                    ) {
                        return Err(A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            format!("{ptr}/{prop_name}"),
                            "@index is only allowed inside a template collection scope",
                        ));
                    }
                }
            }

            new_types.insert(id.to_owned(), (resolved_cat, comp_type.to_owned()));
            nodes.push(spec);
        }

        staged.component_types.extend(new_types);
        Ok(nodes)
    }

    fn merge_validate_and_project(
        &self,
        surface_id: &str,
        staged: &mut TrackedSurface,
        new_specs: Vec<DynamicNodeSpec>,
        max_nodes: usize,
    ) -> Result<Vec<DynamicNodeSpec>, A2uiError> {
        for node in new_specs {
            staged.buffered_specs.insert(node.key.clone(), node);
        }
        if staged.buffered_specs.len() > max_nodes {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::IntegrityError,
                surface_id,
                format!(
                    "buffered component count {} exceeds max_nodes_per_surface ({max_nodes})",
                    staged.buffered_specs.len()
                ),
            ));
        }

        // 1. Validate hierarchy (allowedParents / allowedChildren) for all present edges.
        self.validate_buffered_hierarchy(surface_id, staged)?;

        // 2. Reject cycles and excessive depth immediately (never defer cyclic graphs).
        let mut state: BTreeMap<NodeKey, u8> = BTreeMap::new();
        let mut heights: BTreeMap<NodeKey, usize> = BTreeMap::new();
        let keys: Vec<NodeKey> = staged.buffered_specs.keys().cloned().collect();
        for key in &keys {
            if state.get(key).copied().unwrap_or(0) == 0 {
                let _ = self.check_cycles_and_depth(
                    surface_id,
                    key,
                    &staged.buffered_specs,
                    &mut state,
                    &mut heights,
                    0,
                )?;
            }
        }

        // 3. Project the mountable reachable subgraph starting at "root".
        let root_key = NodeKey::from("root");
        let mut ready_cache = BTreeMap::new();
        if !is_node_ready(&root_key, &staged.buffered_specs, &mut ready_cache) {
            return Ok(Vec::new());
        }
        let mut projected = Vec::new();
        let mut visited = BTreeSet::new();
        project_reachable(
            &root_key,
            &staged.buffered_specs,
            &mut ready_cache,
            &mut visited,
            &mut projected,
        );
        self.apply_stack_flex_metadata(surface_id, &staged.buffered_specs, &mut projected)?;
        Ok(projected)
    }

    fn apply_stack_flex_metadata(
        &self,
        surface_id: &str,
        buffered: &BTreeMap<NodeKey, DynamicNodeSpec>,
        projected: &mut [DynamicNodeSpec],
    ) -> Result<(), A2uiError> {
        // The stack's catalog controls layout, independently of its children's catalogs.
        let v2_stack = |spec: &DynamicNodeSpec| {
            spec.catalog_id
                .as_ref()
                .is_some_and(|id| supports_extended_layout(&id.0))
                && matches!(spec.component_type.as_str(), "Row" | "Column")
        };
        // Keep v1 constraints even for forward references outside the projected tree.
        let mut flex_indices: BTreeMap<NodeKey, Option<usize>> = BTreeMap::new();
        for spec in buffered.values() {
            if v2_stack(spec) || !matches!(spec.component_type.as_str(), "Row" | "Column") {
                continue;
            }
            match &spec.children {
                Some(ChildrenSpec::Static(ids)) => {
                    let mut weighted = Vec::new();
                    for (idx, cid) in ids.iter().enumerate() {
                        if buffered
                            .get(cid)
                            .is_some_and(|c| c.props.contains_key("weight"))
                        {
                            weighted.push(idx);
                        }
                    }
                    if weighted.len() > 1 {
                        return Err(A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            format!("/components/{}/children", spec.key.0),
                            format!(
                                "{} '{}' has {} weighted children; basic-core-v1 supports at most one flexible_child",
                                spec.component_type,
                                spec.key.0,
                                weighted.len()
                            ),
                        ));
                    }
                    flex_indices.insert(spec.key.clone(), weighted.into_iter().next());
                }
                Some(ChildrenSpec::Template { template_node, .. })
                    if buffered
                        .get(template_node)
                        .is_some_and(|c| c.props.contains_key("weight")) =>
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("/components/{}/children", spec.key.0),
                        format!(
                            "{} '{}' template node '{}' must not set 'weight' (single flexible_child only)",
                            spec.component_type, spec.key.0, template_node.0
                        ),
                    ));
                }
                _ => {}
            }
        }
        let weight = |key: &NodeKey| match buffered.get(key)?.props.get("weight")? {
            EvalExpr::Literal(DynamicValue::Number(value)) => Some(*value),
            _ => None,
        };
        for spec in projected {
            if v2_stack(spec) {
                if spec
                    .catalog_id
                    .as_ref()
                    .is_some_and(|id| id.0 == crate::BASIC_CORE_V3_CATALOG_ID)
                {
                    Self::project_child_alignment(surface_id, buffered, spec)?;
                }
                // Only projected copies receive metadata. A full replacement with no weight
                // therefore clears the old allocation, including on template/static switches.
                match &spec.children {
                    Some(ChildrenSpec::Static(ids))
                        if ids.iter().any(|id| weight(id).is_some()) =>
                    {
                        let weights = ids
                            .iter()
                            .map(|id| DynamicValue::Number(weight(id).unwrap_or(0.0)))
                            .collect();
                        spec.props.insert(
                            "__flex_weights".to_owned(),
                            EvalExpr::Literal(DynamicValue::Array(weights)),
                        );
                    }
                    Some(ChildrenSpec::Template { template_node, .. }) => {
                        if let Some(value) = weight(template_node) {
                            spec.props.insert(
                                "__template_weight".to_owned(),
                                EvalExpr::Literal(DynamicValue::Number(value)),
                            );
                        }
                    }
                    _ => {}
                }
            } else if let Some(flex_idx) = flex_indices.get(&spec.key) {
                match flex_idx {
                    Some(idx) => {
                        spec.props.insert(
                            "__flex_index".to_owned(),
                            EvalExpr::Literal(DynamicValue::Number(*idx as f64)),
                        );
                    }
                    None => {
                        spec.props.remove("__flex_index");
                    }
                }
            }
        }
        Ok(())
    }

    // Only the v3 parent interprets this vendor extension. Use projected IDs
    // so unresolved children cannot shift the overrides onto their siblings.
    fn project_child_alignment(
        surface_id: &str,
        buffered: &BTreeMap<NodeKey, DynamicNodeSpec>,
        stack: &mut DynamicNodeSpec,
    ) -> Result<(), A2uiError> {
        const KEY: &str = "org_tekes_cross_axis_align";
        let alignment = |id: &NodeKey| match buffered
            .get(id)
            .and_then(|child| child.opaque_metadata.get(KEY))
        {
            None => Ok(DynamicValue::Null),
            Some(tekes_ui_dynamic::MetadataValue::String(value))
                if matches!(value.as_str(), "start" | "center" | "end" | "stretch") =>
            {
                Ok(DynamicValue::String(value.clone()))
            }
            Some(_) => Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                format!("/components/{}/@metadata/extensions/{KEY}", id.0),
                "expected a literal start, center, end or stretch",
            )),
        };
        let projected = match &stack.children {
            Some(ChildrenSpec::Static(ids)) => {
                let values = ids.iter().map(alignment).collect::<Result<Vec<_>, _>>()?;
                if values.iter().all(DynamicValue::is_null) {
                    return Ok(());
                }
                DynamicValue::Array(values)
            }
            Some(ChildrenSpec::Template { template_node, .. }) => alignment(template_node)?,
            None => return Ok(()),
        };
        if !projected.is_null() {
            stack.props.insert(
                "__cross_axis_align".to_owned(),
                EvalExpr::Literal(projected),
            );
        }
        Ok(())
    }

    fn validate_buffered_hierarchy(
        &self,
        surface_id: &str,
        staged: &TrackedSurface,
    ) -> Result<(), A2uiError> {
        for spec in staged.buffered_specs.values() {
            let Some((parent_cat, parent_type)) = staged.component_types.get(&spec.key.0) else {
                continue;
            };
            let parent_meta = self
                .catalogs
                .get(&parent_cat.0)
                .and_then(|c| c.components.get(parent_type));
            if spec.key.0 == "root"
                && let Some(meta) = parent_meta
                && let Some(allowed_parents) = &meta.allowed_parents
                && !allowed_parents.contains("Surface")
            {
                return Err(A2uiError::validation(
                    A2uiErrorCode::UnallowedParent,
                    surface_id,
                    "/components/root/component",
                    format!("component '{parent_type}' is not allowed under 'Surface'"),
                ));
            }
            for child_key in node_child_keys(spec) {
                let Some((child_cat, child_type)) = staged.component_types.get(&child_key.0) else {
                    continue;
                };
                if supports_extended_layout(&child_cat.0)
                    && !matches!(parent_type.as_str(), "Row" | "Column")
                    && staged
                        .buffered_specs
                        .get(&child_key)
                        .is_some_and(|child| child.props.contains_key("weight"))
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("/components/{}/weight", child_key.0),
                        "weight requires a Row or Column parent",
                    ));
                }
                if let Some(meta) = parent_meta
                    && let Some(allowed_children) = &meta.allowed_children
                    && !allowed_children.contains(child_type)
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::UnallowedChild,
                        surface_id,
                        format!("/components/{}/children", spec.key.0),
                        format!(
                            "child component '{child_type}' is not allowed inside '{parent_type}'"
                        ),
                    ));
                }
                if let Some(child_meta) = self
                    .catalogs
                    .get(&child_cat.0)
                    .and_then(|c| c.components.get(child_type))
                    && let Some(allowed_parents) = &child_meta.allowed_parents
                    && !allowed_parents.contains(parent_type)
                {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::UnallowedParent,
                        surface_id,
                        format!("/components/{}/children", spec.key.0),
                        format!(
                            "component '{child_type}' is not allowed under parent '{parent_type}'"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    fn check_cycles_and_depth(
        &self,
        surface_id: &str,
        key: &NodeKey,
        specs: &BTreeMap<NodeKey, DynamicNodeSpec>,
        visit_state: &mut BTreeMap<NodeKey, u8>,
        heights: &mut BTreeMap<NodeKey, usize>,
        depth: usize,
    ) -> Result<usize, A2uiError> {
        if depth > self.config.max_tree_depth {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::RecursionLimitExceeded,
                surface_id,
                format!(
                    "component graph depth exceeded {}",
                    self.config.max_tree_depth
                ),
            ));
        }
        let Some(spec) = specs.get(key) else {
            return Ok(0);
        };
        visit_state.insert(key.clone(), 1);
        let mut max_child_height = 0usize;
        for child_key in node_child_keys(spec) {
            match visit_state.get(&child_key).copied().unwrap_or(0) {
                1 => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("/components/{}/children", key.0),
                        format!(
                            "cyclic component reference '{}' -> '{}'",
                            key.0, child_key.0
                        ),
                    ));
                }
                0 => {
                    let h = self.check_cycles_and_depth(
                        surface_id,
                        &child_key,
                        specs,
                        visit_state,
                        heights,
                        depth + 1,
                    )?;
                    max_child_height = max_child_height.max(1 + h);
                }
                _ => {
                    let h = heights.get(&child_key).copied().unwrap_or(0);
                    let total_depth = depth + 1 + h;
                    if total_depth > self.config.max_tree_depth {
                        return Err(A2uiError::generic_surface(
                            A2uiErrorCode::RecursionLimitExceeded,
                            surface_id,
                            format!(
                                "component graph depth exceeded {}",
                                self.config.max_tree_depth
                            ),
                        ));
                    }
                    max_child_height = max_child_height.max(1 + h);
                }
            }
        }
        visit_state.insert(key.clone(), 2);
        heights.insert(key.clone(), max_child_height);
        Ok(max_child_height)
    }

    fn check_fields(
        &self,
        obj: &serde_json::Map<String, Value>,
        allowed: &[&str],
        surface_id: &str,
        path: &str,
        diags: &mut Vec<A2uiDiagnostic>,
    ) -> Result<(), A2uiError> {
        for key in obj.keys().filter(|k| !allowed.contains(&k.as_str())) {
            if is_single_at_reserved_key(key) {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::InvalidReservedKey,
                    surface_id,
                    format!("unknown reserved key '{key}' at '{path}'"),
                ));
            }
            if self.config.validation_mode == A2uiValidationMode::Strict {
                return Err(A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{path}/{key}"),
                    "unexpected field",
                ));
            }
            diags.push(A2uiDiagnostic {
                severity: A2uiDiagnosticSeverity::Warning,
                code: "RELAXED_IGNORED".to_owned(),
                message: format!("dropped unknown field '{path}/{key}'"),
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn normalize_expr(
        &self,
        value: &Value,
        surface_id: &str,
        default_catalog: Option<&CatalogId>,
        path: &str,
        origin: Origin,
        depth: usize,
        diags: &mut Vec<A2uiDiagnostic>,
    ) -> Result<EvalExpr, A2uiError> {
        let max_depth = match origin {
            Origin::Agent { max_depth } => max_depth,
            Origin::Binding | Origin::Action => self.config.max_expr_depth,
        };
        if depth > max_depth {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::RecursionLimitExceeded,
                surface_id,
                format!("expression nesting exceeded max depth {max_depth}"),
            ));
        }
        let Some(obj) = value.as_object() else {
            let unescaped = unescape_literal_object(value, surface_id, path, depth, max_depth)?;
            return Ok(EvalExpr::Literal(json_to_dynamic(&unescaped)));
        };

        if obj.contains_key("@path") {
            if obj.len() != 1 {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::InvalidReservedKey,
                    surface_id,
                    format!("DataBinding object at '{path}' must only contain '@path'"),
                ));
            }
            let raw_path = obj["@path"].as_str().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{path}/@path"),
                    "@path must be a string",
                )
            })?;
            return Ok(EvalExpr::DataRef(raw_path.to_owned()));
        }

        if obj.contains_key("@call") {
            let name = obj["@call"].as_str().ok_or_else(|| {
                A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{path}/@call"),
                    "@call must be a string",
                )
            })?;
            self.check_fields(
                obj,
                &["@call", "catalogId", "args"],
                surface_id,
                path,
                diags,
            )?;
            if name == "@index" {
                if obj.contains_key("catalogId") || origin.is_agent() {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        path,
                        "@index requires a collection scope and cannot specify catalogId",
                    ));
                }
                if let Some(raw_args) = obj.get("args") {
                    let args = raw_args.as_object().ok_or_else(|| {
                        A2uiError::validation(
                            A2uiErrorCode::ValidationFailed,
                            surface_id,
                            format!("{path}/args"),
                            "@index args must be an object",
                        )
                    })?;
                    self.check_fields(
                        args,
                        &["offset"],
                        surface_id,
                        &format!("{path}/args"),
                        diags,
                    )?;
                    if let Some(offset) = args.get("offset") {
                        if let Some(offset) = offset.as_i64() {
                            return Ok(EvalExpr::CollectionIndex { offset });
                        }
                        let ptr = format!("{path}/args/offset");
                        validate_prop_value(
                            &PropSchema::DynamicNumber,
                            offset,
                            surface_id,
                            &ptr,
                            false,
                        )?;
                        let offset = self.normalize_expr(
                            offset,
                            surface_id,
                            default_catalog,
                            &ptr,
                            origin,
                            depth + 1,
                            diags,
                        )?;
                        return Ok(EvalExpr::CollectionIndexWithOffset {
                            offset: Box::new(offset),
                        });
                    }
                }
                return Ok(EvalExpr::CollectionIndex { offset: 0 });
            }
            if name.starts_with('@') {
                return Err(A2uiError::generic_surface(
                    A2uiErrorCode::InvalidReservedKey,
                    surface_id,
                    format!("unknown system function '{name}' at '{path}'"),
                ));
            }

            if !crate::is_valid_uax31(name) {
                return Err(A2uiError::validation(
                    A2uiErrorCode::ValidationFailed,
                    surface_id,
                    format!("{path}/@call"),
                    "invalid function identifier",
                ));
            }
            // JSON calls inherit only the surface default. String interpolation
            // has its own scope, handled by validate_inline_calls below.
            let explicit_cat = match obj.get("catalogId") {
                None => None,
                Some(Value::String(id)) => Some(id.as_str()),
                Some(_) => {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{path}/catalogId"),
                        "catalogId must be a string",
                    ));
                }
            };
            let resolved_cat =
                self.resolve_catalog_strict(explicit_cat, default_catalog, surface_id, true, None)?;

            let mut args = BTreeMap::new();
            if let Some(fn_meta) = self
                .catalogs
                .get(&resolved_cat.0)
                .and_then(|c| c.functions.get(name))
            {
                if origin.is_agent() && fn_meta.policy.callers == CallerScope::LocalOnly {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        path,
                        format!("function '{name}' is rendererOnly"),
                    ));
                }
                if !origin.is_agent() && fn_meta.policy.callers == CallerScope::RemoteOnly {
                    return Err(A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        path,
                        format!("agentOnly function '{name}' cannot be bound in UI expressions"),
                    ));
                }
                if fn_meta.policy.activation_required && origin != Origin::Action {
                    return Err(A2uiError::generic_surface(
                        A2uiErrorCode::ExpressionError,
                        surface_id,
                        format!("function '{name}' requires user activation"),
                    ));
                }
                if let Some(args_meta) = &fn_meta.args_meta {
                    validate_function_args(
                        name,
                        args_meta,
                        obj.get("args"),
                        surface_id,
                        &format!("{path}/args"),
                    )?;
                    for (key, value) in &args_meta.defaults {
                        if obj.get("args").and_then(|m| m.get(key)).is_none()
                            && let Some(schema) = args_meta.arg_schemas.get(key)
                        {
                            validate_prop_value(
                                schema,
                                value,
                                surface_id,
                                &format!("{path}/args/{key}"),
                                false,
                            )?;
                            args.insert(key.clone(), EvalExpr::Literal(json_to_dynamic(value)));
                        }
                    }
                }
            }

            if !origin.is_agent()
                && name == "formatString"
                && let Some(args_obj) = obj.get("args").and_then(Value::as_object)
                && let Some(Value::String(tpl)) = args_obj.get("value")
            {
                validate_inline_calls(tpl, depth, max_depth, &|callee| {
                    let policy = self
                        .catalogs
                        .get(&resolved_cat.0)
                        .and_then(|catalog| catalog.functions.get(callee))
                        .map(|meta| &meta.policy);
                    if callee == "openUrl"
                        || policy.is_some_and(|p| {
                            p.activation_required || p.callers == CallerScope::RemoteOnly
                        })
                    {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::PermissionDenied,
                            format!("function '{callee}' is forbidden in formatString"),
                        ));
                    }
                    Ok(())
                })
                .map_err(|err| A2uiError::from_runtime_error(&err, surface_id))?;
            }

            if let Some(args_val) = obj.get("args") {
                let args_obj = args_val.as_object().ok_or_else(|| {
                    A2uiError::validation(
                        A2uiErrorCode::ValidationFailed,
                        surface_id,
                        format!("{path}/args"),
                        "function call 'args' must be an object",
                    )
                })?;
                for (k, v) in args_obj {
                    if !origin.is_agent()
                        && (name == "and" || name == "or")
                        && k == "values"
                        && let Some(items) = v.as_array()
                    {
                        args.insert(
                            "__len".to_owned(),
                            EvalExpr::Literal(DynamicValue::Number(items.len() as f64)),
                        );
                        for (idx, item) in items.iter().enumerate() {
                            args.insert(
                                format!("__v_{idx}"),
                                self.normalize_expr(
                                    item,
                                    surface_id,
                                    default_catalog,
                                    &format!("{path}/args/values/{idx}"),
                                    origin,
                                    depth + 1,
                                    diags,
                                )?,
                            );
                        }
                        continue;
                    }
                    args.insert(
                        k.clone(),
                        self.normalize_expr(
                            v,
                            surface_id,
                            default_catalog,
                            &format!("{path}/args/{k}"),
                            origin,
                            depth + 1,
                            diags,
                        )?,
                    );
                }
            }

            return Ok(EvalExpr::FunctionCall {
                catalog_id: Some(resolved_cat),
                name: name.to_owned(),
                args,
            });
        }

        let unescaped = unescape_literal_object(value, surface_id, path, depth, max_depth)?;
        Ok(EvalExpr::Literal(json_to_dynamic(&unescaped)))
    }

    fn normalize_action(
        &self,
        value: &Value,
        surface_id: &str,
        default_catalog: Option<&CatalogId>,
        path: &str,
        diags: &mut Vec<A2uiDiagnostic>,
    ) -> Result<ActionSpec, A2uiError> {
        let obj = value.as_object().ok_or_else(|| {
            A2uiError::generic_surface(
                A2uiErrorCode::InvalidAction,
                surface_id,
                format!("action at '{path}' must be an object"),
            )
        })?;
        self.check_fields(obj, &["event", "functionCall"], surface_id, path, diags)?;
        let has_event = obj.contains_key("event");
        let has_call = obj.contains_key("functionCall");
        if has_event == has_call {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::InvalidAction,
                surface_id,
                format!("action at '{path}' must contain exactly one of 'event' or 'functionCall'"),
            ));
        }
        if has_event {
            let ev = obj["event"].as_object().ok_or_else(|| {
                A2uiError::generic_surface(
                    A2uiErrorCode::InvalidAction,
                    surface_id,
                    format!("action.event at '{path}' must be an object"),
                )
            })?;
            self.check_fields(
                ev,
                &["name", "userMessage", "context"],
                surface_id,
                &format!("{path}/event"),
                diags,
            )?;
            let name = ev
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    A2uiError::generic_surface(
                        A2uiErrorCode::InvalidAction,
                        surface_id,
                        format!("action.event at '{path}' requires non-empty 'name'"),
                    )
                })?
                .to_owned();
            let mut payload = BTreeMap::new();
            if let Some(um) = ev.get("userMessage") {
                validate_prop_value(
                    &PropSchema::DynamicString,
                    um,
                    surface_id,
                    &format!("{path}/event/userMessage"),
                    false,
                )?;
                payload.insert(
                    INTERNAL_USER_MESSAGE_KEY.to_owned(),
                    self.normalize_expr(
                        um,
                        surface_id,
                        default_catalog,
                        &format!("{path}/event/userMessage"),
                        Origin::Action,
                        0,
                        diags,
                    )?,
                );
            }
            if let Some(ctx_val) = ev.get("context") {
                let ctx_obj = ctx_val.as_object().ok_or_else(|| {
                    A2uiError::generic_surface(
                        A2uiErrorCode::InvalidAction,
                        surface_id,
                        format!("action.event.context at '{path}' must be an object"),
                    )
                })?;
                for (k, v) in ctx_obj {
                    if k == INTERNAL_USER_MESSAGE_KEY || v.is_null() {
                        return Err(A2uiError::generic_surface(
                            A2uiErrorCode::InvalidAction,
                            surface_id,
                            "invalid action context key or null value",
                        ));
                    }
                    payload.insert(
                        k.clone(),
                        self.normalize_expr(
                            v,
                            surface_id,
                            default_catalog,
                            &format!("{path}/event/context/{k}"),
                            Origin::Action,
                            0,
                            diags,
                        )?,
                    );
                }
            }
            Ok(ActionSpec::EmitEvent { name, payload })
        } else {
            let call = self.normalize_expr(
                &obj["functionCall"],
                surface_id,
                default_catalog,
                &format!("{path}/functionCall"),
                Origin::Action,
                0,
                diags,
            )?;
            match call {
                EvalExpr::FunctionCall {
                    catalog_id,
                    name,
                    args,
                } => Ok(ActionSpec::InvokeFunction {
                    catalog_id,
                    name,
                    args,
                }),
                _ => Err(A2uiError::generic_surface(
                    A2uiErrorCode::InvalidAction,
                    surface_id,
                    format!("action.functionCall at '{path}' must be a valid FunctionCall"),
                )),
            }
        }
    }

    fn outbound_surface(
        &self,
        session: Option<&SessionId>,
        event: &DynamicOutboundEvent,
    ) -> Result<Option<&TrackedSurface>, A2uiError> {
        let (owner, surface) = match event {
            DynamicOutboundEvent::UserAction { surface, .. }
            | DynamicOutboundEvent::RemoteFunctionCall { surface, .. } => {
                (&surface.session_id, Some(surface))
            }
            DynamicOutboundEvent::LocalFunctionResponse {
                session_id,
                surface,
                ..
            }
            | DynamicOutboundEvent::RuntimeError {
                session_id,
                surface,
                ..
            } => (session_id, surface.as_ref()),
        };
        let invalid = || {
            A2uiError::generic_surface(
                A2uiErrorCode::IntegrityError,
                surface.map_or("", |s| s.surface_id.as_str()),
                "unknown or stale outbound surface or session",
            )
        };
        if session.is_some_and(|id| id != owner) {
            return Err(invalid());
        }
        let Some(surface) = surface else {
            return Ok(None);
        };
        if owner != &surface.session_id {
            return Err(invalid());
        }
        if !self.has_tracked_surfaces {
            return Ok(None);
        }
        self.surfaces
            .get(&(owner.clone(), surface.surface_id.clone()))
            .filter(|s| s.generation == surface.generation)
            .map(Some)
            .ok_or_else(invalid)
    }

    fn encode_for_session(
        &self,
        session_id: Option<&SessionId>,
        outbound: DynamicOutboundEvent,
    ) -> Result<String, A2uiError> {
        let tracked = self.outbound_surface(session_id, &outbound)?;
        let msg = match outbound {
            DynamicOutboundEvent::UserAction {
                surface,
                source_node,
                catalog_id,
                action_name,
                context,
            } => {
                let mut user_message = None;
                let mut out_ctx = BTreeMap::new();
                for (k, v) in context {
                    if k == INTERNAL_USER_MESSAGE_KEY {
                        user_message = v.as_str().map(ToOwned::to_owned);
                    } else {
                        out_ctx.insert(k, dynamic_to_json(&v));
                    }
                }
                let metadata = tracked
                    .filter(|s| !s.action_extensions.is_empty())
                    .map(|s| serde_json::json!({"extensions":s.action_extensions}));
                let default_cat = tracked.and_then(|s| s.default_catalog.as_ref());
                let include_catalog = default_cat.is_none_or(|d| d != &catalog_id);
                let timestamp = match &self.config.timestamp_override {
                    Some(raw) => {
                        if !is_valid_rfc3339_timestamp(raw) {
                            return Err(A2uiError::validation(
                                A2uiErrorCode::ValidationFailed,
                                &surface.surface_id,
                                "/action/timestamp",
                                "invalid timestamp_override: must be valid RFC 3339",
                            ));
                        }
                        raw.clone()
                    }
                    None => format_utc_rfc3339_now(),
                };
                A2uiOutboundMessage::Action(A2uiActionPayload {
                    name: action_name,
                    user_message,
                    surface_id: surface.surface_id,
                    source_component_id: source_node.0,
                    catalog_id: include_catalog.then_some(catalog_id.0),
                    timestamp,
                    context: out_ctx,
                    metadata,
                })
            }
            DynamicOutboundEvent::RemoteFunctionCall {
                surface,
                call_id,
                catalog_id,
                function_name,
                args,
            } => {
                if !crate::is_valid_uax31(&function_name) {
                    return Err(A2uiError::generic_call(
                        A2uiErrorCode::InvalidFunctionCall,
                        call_id.0,
                        format!(
                            "reserved system function '{function_name}' cannot be sent to agent"
                        ),
                    ));
                }
                if let Some(meta) = self
                    .catalogs
                    .get(&catalog_id.0)
                    .and_then(|c| c.functions.get(&function_name))
                    && (meta.policy.callers != CallerScope::LocalOrRemote
                        || meta.policy.activation_required)
                {
                    return Err(A2uiError::generic_call(
                        A2uiErrorCode::ExpressionError,
                        call_id.0,
                        "catalog policy forbids forwarding function to agent",
                    ));
                }
                let json_args = args
                    .into_iter()
                    .map(|(k, v)| (k, dynamic_to_json(&v)))
                    .collect();
                A2uiOutboundMessage::CallAgentFunction(A2uiCallAgentFunctionPayload {
                    surface_id: surface.surface_id,
                    function_call_id: call_id.0,
                    call_name: function_name,
                    catalog_id: catalog_id.0,
                    args: json_args,
                })
            }
            DynamicOutboundEvent::LocalFunctionResponse {
                call_id, outcome, ..
            } => {
                let payload = match outcome {
                    Ok(value) => A2uiFunctionResponsePayload::Value {
                        function_call_id: call_id.0,
                        value: dynamic_to_json(&value),
                    },
                    Err(err) => {
                        let mapped = A2uiError::from_runtime_error(&err, "");
                        A2uiFunctionResponsePayload::Error {
                            function_call_id: call_id.0,
                            code: mapped.code().as_str().to_owned(),
                            message: err.message,
                        }
                    }
                };
                A2uiOutboundMessage::RendererFunctionResponse(payload)
            }
            DynamicOutboundEvent::RuntimeError { surface, error, .. } => {
                let fallback = surface.as_ref().map_or("", |s| s.surface_id.as_str());
                let mapped = A2uiError::from_runtime_error(&error, fallback);
                A2uiOutboundMessage::Error(mapped.payload)
            }
        };
        Ok(msg.to_json_value().to_string())
    }
}

// The protocol-neutral InvokeLocalFunction accepts resolved values. Route nested
// RPCs through the same runtime policy checks as the outer call and keep their
// responses private. Pure decode never executes a host function.
struct RpcContext<'a> {
    runtime: Option<&'a mut DynamicRuntime>,
    session: Option<&'a SessionId>,
    surface: Option<&'a str>,
    call_id: &'a str,
}

impl RpcContext<'_> {
    fn invalid(&self, message: &str) -> A2uiError {
        A2uiError::function_response_error(
            A2uiErrorCode::InvalidFunctionCall,
            self.call_id,
            message,
        )
    }

    fn prepare_call(
        &mut self,
        expr: EvalExpr,
        remaining: usize,
    ) -> Result<DynamicSurfaceMutation, A2uiError> {
        let EvalExpr::FunctionCall {
            catalog_id: Some(catalog_id),
            name,
            args,
        } = expr
        else {
            return Err(self.invalid("expected a catalog function"));
        };
        let mut resolved = BTreeMap::new();
        for (key, arg) in args {
            let value = match arg {
                EvalExpr::Literal(value) => value,
                EvalExpr::DataRef(path) => {
                    let path = DataPath::parse(&path)
                        .and_then(|p| p.resolve_in(&EvalScope::Root))
                        .map_err(|err| self.invalid(&err.message))?;
                    let empty = DataStore::new();
                    let data = match (self.surface, self.runtime.as_deref(), self.session) {
                        (None, _, _) => &empty,
                        (Some(sid), Some(rt), Some(session)) => rt
                            .surface_data(session, sid)
                            .ok_or_else(|| self.invalid("unknown RPC surface"))?,
                        _ => return Err(self.invalid("surface data requires a live RPC session")),
                    };
                    data.get(&path).cloned().unwrap_or(DynamicValue::Null)
                }
                EvalExpr::FunctionCall { .. } => {
                    // Normalization already proved this descent is within the limit.
                    let child_budget = remaining - 1;
                    let nested = self.prepare_call(arg, child_budget)?;
                    let (Some(runtime), Some(session)) =
                        (self.runtime.as_deref_mut(), self.session)
                    else {
                        return Err(self.invalid("nested calls require a live RPC session"));
                    };
                    let mut sink = RecordingSink::default();
                    runtime
                        .apply_mutation_with_expr_limit(session, nested, child_budget, &mut sink)
                        .map_err(|err| self.invalid(&err.message))?;
                    let Some(DynamicOutboundEvent::LocalFunctionResponse { outcome, .. }) =
                        sink.events.pop()
                    else {
                        return Err(self.invalid("missing nested function response"));
                    };
                    outcome.map_err(|err| {
                        A2uiError::function_response_error(
                            A2uiError::from_runtime_error(&err, "").code(),
                            self.call_id,
                            err.message,
                        )
                    })?
                }
                _ => return Err(self.invalid("collection index outside template")),
            };
            resolved.insert(key, value);
        }
        Ok(DynamicSurfaceMutation::InvokeLocalFunction {
            surface_id: self.surface.map(str::to_owned),
            call_id: CallId(self.call_id.to_owned()),
            catalog_id,
            function_name: name,
            args: resolved,
        })
    }
}

enum SurfaceCommitAction {
    None,
    Upsert {
        surface_id: String,
        tracked: TrackedSurface,
    },
    Delete {
        surface_id: String,
    },
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    (y, m as u32, d as u32)
}

fn format_utc_rfc3339_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;
    let second = sod % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn is_valid_rfc3339_timestamp(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    let digits = |start: usize, len: usize| -> Option<u32> {
        let slice = raw.get(start..start + len)?;
        if !slice.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        slice.parse::<u32>().ok()
    };
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return false;
    }
    let (Some(year), Some(month), Some(day), Some(hour), Some(min), Some(sec)) = (
        digits(0, 4),
        digits(5, 2),
        digits(8, 2),
        digits(11, 2),
        digits(14, 2),
        digits(17, 2),
    ) else {
        return false;
    };
    if !(1..=12).contains(&month) || hour > 23 || min > 59 || sec > 59 {
        return false;
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if day < 1 || day > max_day {
        return false;
    }
    let mut idx = 19usize;
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        let frac_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == frac_start {
            return false;
        }
    }
    match bytes.get(idx) {
        Some(b'Z' | b'z') => idx + 1 == bytes.len(),
        Some(b'+' | b'-') => {
            if bytes.len() != idx + 6 || bytes[idx + 3] != b':' {
                return false;
            }
            let (Some(oh), Some(om)) = (digits(idx + 1, 2), digits(idx + 4, 2)) else {
                return false;
            };
            oh <= 23 && om <= 59
        }
        _ => false,
    }
}

fn node_child_keys(spec: &DynamicNodeSpec) -> Vec<NodeKey> {
    let mut out = Vec::new();
    if let Some(child) = &spec.single_child {
        out.push(child.clone());
    }
    if let Some(children) = &spec.children {
        match children {
            ChildrenSpec::Static(list) => out.extend(list.iter().cloned()),
            ChildrenSpec::Template { template_node, .. } => out.push(template_node.clone()),
        }
    }
    out
}

fn is_node_ready(
    key: &NodeKey,
    specs: &BTreeMap<NodeKey, DynamicNodeSpec>,
    cache: &mut BTreeMap<NodeKey, bool>,
) -> bool {
    if let Some(&cached) = cache.get(key) {
        return cached;
    }
    let Some(spec) = specs.get(key) else {
        cache.insert(key.clone(), false);
        return false;
    };
    let ready = if let Some(child) = &spec.single_child {
        is_node_ready(child, specs, cache)
    } else if matches!(spec.component_type.as_str(), "Tabs" | "Modal") {
        match &spec.children {
            Some(ChildrenSpec::Static(list)) => {
                list.iter().all(|cid| is_node_ready(cid, specs, cache))
            }
            _ => false,
        }
    } else {
        true
    };
    cache.insert(key.clone(), ready);
    ready
}

fn project_reachable(
    key: &NodeKey,
    specs: &BTreeMap<NodeKey, DynamicNodeSpec>,
    ready_cache: &mut BTreeMap<NodeKey, bool>,
    visited: &mut BTreeSet<NodeKey>,
    out: &mut Vec<DynamicNodeSpec>,
) {
    if !visited.insert(key.clone()) {
        return;
    }
    let Some(spec) = specs.get(key) else {
        return;
    };
    let mut projected = spec.clone();
    if let Some(child) = &spec.single_child {
        project_reachable(child, specs, ready_cache, visited, out);
    } else if let Some(children) = &spec.children {
        match children {
            ChildrenSpec::Static(list) => {
                let ready_children: Vec<NodeKey> = list
                    .iter()
                    .filter(|cid| is_node_ready(cid, specs, ready_cache))
                    .cloned()
                    .collect();
                for cid in &ready_children {
                    project_reachable(cid, specs, ready_cache, visited, out);
                }
                projected.children = Some(ChildrenSpec::Static(ready_children));
            }
            ChildrenSpec::Template { template_node, .. } => {
                if is_node_ready(template_node, specs, ready_cache) {
                    project_reachable(template_node, specs, ready_cache, visited, out);
                } else {
                    projected.children = Some(ChildrenSpec::Static(Vec::new()));
                }
            }
        }
    }
    out.push(projected);
}

fn is_dynamic_binding_or_call(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    (obj.contains_key("@path") && obj.len() == 1 && obj["@path"].is_string())
        || (obj.contains_key("@call") && obj["@call"].is_string())
}

fn validate_prop_value(
    schema: &PropSchema,
    val: &Value,
    surface_id: &str,
    path: &str,
    allow_svg_path: bool,
) -> Result<(), A2uiError> {
    let fail = |msg: &str| {
        Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            msg,
        ))
    };
    match schema {
        PropSchema::DynamicString => {
            if val.is_string() || is_dynamic_binding_or_call(val) {
                Ok(())
            } else {
                fail("expected string, @path binding, or @call expression")
            }
        }
        PropSchema::DynamicNumber => {
            if val.is_number() || is_dynamic_binding_or_call(val) {
                Ok(())
            } else {
                fail("expected number, @path binding, or @call expression")
            }
        }
        PropSchema::DynamicBoolean => {
            if val.is_boolean() || is_dynamic_binding_or_call(val) {
                Ok(())
            } else {
                fail("expected boolean, @path binding, or @call expression")
            }
        }
        PropSchema::DynamicStringList => {
            if is_dynamic_binding_or_call(val) {
                return Ok(());
            }
            if let Some(arr) = val.as_array()
                && arr.iter().all(Value::is_string)
            {
                return Ok(());
            }
            fail("expected string array, @path binding, or @call expression")
        }
        PropSchema::DynamicValue | PropSchema::Any => Ok(()),
        PropSchema::StringLiteral => {
            if val.is_string() {
                Ok(())
            } else {
                fail("expected string literal")
            }
        }
        PropSchema::StringEnum(allowed) => {
            if let Some(s) = val.as_str()
                && allowed.iter().any(|a| a == s)
            {
                Ok(())
            } else {
                fail(&format!(
                    "value does not match supported enum variants: {}",
                    allowed.join(", ")
                ))
            }
        }
        PropSchema::Number => {
            if val.as_f64().is_some_and(f64::is_finite) {
                Ok(())
            } else {
                fail("expected finite number")
            }
        }
        PropSchema::Integer { min } => {
            let Some(i) = val.as_i64() else {
                return fail("expected integer");
            };
            if let Some(lo) = min
                && i < *lo
            {
                return fail(&format!("integer {i} is below minimum {lo}"));
            }
            Ok(())
        }
        PropSchema::Boolean => {
            if val.is_boolean() {
                Ok(())
            } else {
                fail("expected boolean")
            }
        }
        PropSchema::Child => {
            if val.is_string() {
                Ok(())
            } else {
                fail("expected ComponentId string")
            }
        }
        PropSchema::ChildList => {
            if let Some(arr) = val.as_array() {
                if arr.iter().all(Value::is_string) {
                    Ok(())
                } else {
                    fail("ChildList array entries must be ComponentId strings")
                }
            } else if let Some(obj) = val.as_object() {
                if obj.len() == 2
                    && obj.get("componentId").is_some_and(Value::is_string)
                    && obj.get("path").is_some_and(Value::is_string)
                {
                    Ok(())
                } else {
                    fail("ChildList template must have exactly 'componentId' and 'path' strings")
                }
            } else {
                fail("expected ChildList array or template object")
            }
        }
        PropSchema::Action => {
            if val.is_object() {
                Ok(())
            } else {
                fail("expected action object")
            }
        }
        PropSchema::IconName(allowed) => {
            if let Some(s) = val.as_str() {
                if allowed.contains(s) {
                    Ok(())
                } else {
                    fail(&format!("unknown icon name '{s}'"))
                }
            } else if let Some(obj) = val.as_object() {
                if obj.contains_key("@path") && obj.len() == 1 && obj["@path"].is_string() {
                    Ok(())
                } else if obj.contains_key("svgPath") {
                    if allow_svg_path {
                        Ok(())
                    } else {
                        fail("Icon.name.svgPath is not enabled in this catalog")
                    }
                } else {
                    fail("invalid Icon.name object")
                }
            } else {
                fail("expected icon name string or DataBinding")
            }
        }
        PropSchema::TabsList => {
            let Some(arr) = val.as_array() else {
                return fail("Tabs.tabs must be an array");
            };
            if arr.is_empty() {
                return fail("Tabs.tabs must contain at least 1 tab");
            }
            for item in arr {
                let Some(obj) = item.as_object() else {
                    return fail("tab entry must be an object");
                };
                if !obj.contains_key("title") || !obj.get("child").is_some_and(Value::is_string) {
                    return fail("tab entry requires 'title' and string 'child'");
                }
                if obj.len() != 2 {
                    return fail("tab entry must contain only 'title' and 'child'");
                }
                validate_prop_value(
                    &PropSchema::DynamicString,
                    &obj["title"],
                    surface_id,
                    path,
                    allow_svg_path,
                )?;
            }
            Ok(())
        }
        PropSchema::ChoiceOptions => {
            let Some(arr) = val.as_array() else {
                return fail("ChoicePicker.options must be an array");
            };
            for item in arr {
                let Some(obj) = item.as_object() else {
                    return fail("ChoicePicker option must be an object");
                };
                if !obj.contains_key("label") || !obj.get("value").is_some_and(Value::is_string) {
                    return fail("ChoicePicker option requires 'label' and string 'value'");
                }
                if obj.len() != 2 {
                    return fail("ChoicePicker option must contain only 'label' and 'value'");
                }
                validate_prop_value(
                    &PropSchema::DynamicString,
                    &obj["label"],
                    surface_id,
                    path,
                    allow_svg_path,
                )?;
            }
            Ok(())
        }
        PropSchema::BooleanArrayDynamic { min_items } => {
            let Some(arr) = val.as_array() else {
                return fail("expected array of DynamicBoolean");
            };
            if let Some(min) = min_items
                && arr.len() < *min
            {
                return fail(&format!(
                    "array length {} is below minimum {min}",
                    arr.len()
                ));
            }
            for item in arr {
                validate_prop_value(
                    &PropSchema::DynamicBoolean,
                    item,
                    surface_id,
                    path,
                    allow_svg_path,
                )?;
            }
            Ok(())
        }
        PropSchema::StringOrArrayDynamic => {
            if val.is_string() || val.is_array() || is_dynamic_binding_or_call(val) {
                Ok(())
            } else {
                fail("expected string, array, @path binding, or @call expression")
            }
        }
    }
}

pub(crate) fn validate_function_args(
    fn_name: &str,
    meta: &ArgSchemaMeta,
    raw_args: Option<&Value>,
    surface_id: &str,
    path: &str,
) -> Result<(), A2uiError> {
    let empty = serde_json::Map::new();
    let args = match raw_args {
        None => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => {
            return Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                path,
                format!("function '{fn_name}' args must be an object"),
            ));
        }
    };
    for req in &meta.required_args {
        if !args.contains_key(req) {
            return Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                format!("{path}/{req}"),
                format!("function '{fn_name}' missing required argument '{req}'"),
            ));
        }
    }
    if !meta.any_of_required.is_empty()
        && !meta
            .any_of_required
            .iter()
            .any(|group| group.iter().all(|k| args.contains_key(k)))
    {
        return Err(A2uiError::validation(
            A2uiErrorCode::ValidationFailed,
            surface_id,
            path,
            format!("function '{fn_name}' missing required alternative argument"),
        ));
    }
    for (k, v) in args {
        if let Some(schema) = meta.arg_schemas.get(k) {
            validate_prop_value(schema, v, surface_id, &format!("{path}/{k}"), false)?;
        } else if meta.reject_unknown_args {
            return Err(A2uiError::validation(
                A2uiErrorCode::ValidationFailed,
                surface_id,
                format!("{path}/{k}"),
                format!("unknown argument '{k}' for function '{fn_name}'"),
            ));
        }
    }
    Ok(())
}

impl ProtocolAdapter for A2uiAdapter {
    type Inbound = String;
    type Outbound = String;
    type CodecError = A2uiError;

    fn max_expr_depth(&self) -> Option<usize> {
        Some(self.config.max_expr_depth)
    }

    /// Pure, side-effect-free decoding against registered catalog schemas.
    /// Does **not** mutate session surface state or permissions.
    fn decode(
        &mut self,
        inbound: Self::Inbound,
    ) -> Result<DynamicSurfaceMutation, Self::CodecError> {
        let mut diags = Vec::new();
        let mut blocked = Vec::new();
        let (mutation, _commit) =
            self.prepare_message(None, None, &inbound, &mut diags, &mut blocked)?;
        Ok(mutation)
    }

    fn encode(
        &mut self,
        outbound: DynamicOutboundEvent,
    ) -> Result<Self::Outbound, Self::CodecError> {
        self.encode_for_session(None, outbound)
    }
}
