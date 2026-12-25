//! Deterministic offline A2UI v1.0 fixtures and custom `ops/v1` domain catalog.
//!
//! Strictly separates:
//! 1. Executable TekesUI subset fixtures (basic-core-v1 and opt-in basic-core-v2);
//! 2. Official Basic Catalog v1.0 target-form fixtures (`OFFICIAL_BASIC_CATALOG_ID`),
//!    retained purely as schema/rejection fixtures and never advertised by the P1 runtime.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, A2uiConfig, A2uiValidationMode, BASIC_CORE_V1_CATALOG_ID,
    BasicCatalogHostPorts, BasicCoreAssembly, basic_core_v1_catalog_definition,
    build_basic_core_v1_catalog, validate_catalog_definition,
};
use tekes_ui_controls::ScrollArea;
use tekes_ui_controls::composition::{
    ComponentId, Content, ScrollContent, StatusBadgeContent, StatusBadgePresentation,
};
use tekes_ui_controls::extended::StatusBadge;
use tekes_ui_dynamic::{
    BuildContext, CallerScope, CatalogComponentAdapter, CatalogFunctionAdapter, DynamicRuntime,
    DynamicValue, FunctionEvalContext, InvocationPolicy, LocalCatalog, LocalCatalogRegistry,
    ResourceQuota, RuntimeError, RuntimeErrorKind, SessionId, UpdateOutcome,
};

pub const OPS_CATALOG_ID: &str = "https://example.com/catalogs/ops/v1/catalog.json";
pub const TICKET_SURFACE_ID: &str = "ticket_form_1";
pub const OPS_SURFACE_ID: &str = "ops_board";
pub const RPC_SURFACE_ID: &str = "rpc_board";
pub const ERROR_SURFACE_ID: &str = "empty_error_board";
pub const IMAGE_SURFACE_ID: &str = "image_showcase";
pub const IMAGE_PREVIEW_URL: &str = "https://example.com/preview-64.png";
pub const IMAGE_BLOCKED_URL: &str = "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=";

/// Representative showcase scenes shared by `examples/a2ui-consumer` and Gallery verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneKind {
    Form,
    FormFocused,
    FormValid,
    List,
    Error,
    Image,
    Layout,
}

impl SceneKind {
    pub const ALL: [Self; 7] = [
        Self::Form,
        Self::FormFocused,
        Self::FormValid,
        Self::List,
        Self::Error,
        Self::Image,
        Self::Layout,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Form => "form",
            Self::FormFocused => "form-focused",
            Self::FormValid => "form-valid",
            Self::List => "list",
            Self::Error => "error",
            Self::Image => "image",
            Self::Layout => "layout",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "form" => Some(Self::Form),
            "form-focused" => Some(Self::FormFocused),
            "form-valid" => Some(Self::FormValid),
            "list" => Some(Self::List),
            "error" => Some(Self::Error),
            "image" => Some(Self::Image),
            "layout" => Some(Self::Layout),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct OpsStatusBadgeAdapter;

impl CatalogComponentAdapter for OpsStatusBadgeAdapter {
    fn component_type(&self) -> &str {
        "OpsStatusBadge"
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let label = ctx
            .props
            .get("label")
            .and_then(DynamicValue::as_str)
            .unwrap_or("Online");
        let badge = StatusBadgeContent::new(StatusBadge::Succeeded, label)
            .map_err(|e| {
                RuntimeError::new(
                    RuntimeErrorKind::CompositionViolation,
                    format!("OpsStatusBadge: {e:?}"),
                )
            })?
            .with_presentation(StatusBadgePresentation::Dot);
        Ok(Content::new(id, badge))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let label = ctx
            .props
            .get("label")
            .and_then(DynamicValue::as_str)
            .unwrap_or("Online");
        if let Some(badge) = content.component_mut::<StatusBadgeContent>() {
            badge
                .update(StatusBadge::Succeeded, label, None, None, false)
                .map_err(|e| {
                    RuntimeError::new(
                        RuntimeErrorKind::CompositionViolation,
                        format!("OpsStatusBadge update: {e:?}"),
                    )
                })?;
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

/// Fixed-slot real `ScrollContent` wrapper around a single A2UI child (e.g. `List`),
/// so streaming rows insert incrementally inside `ListContent` while scroll offset stays pinned.
#[derive(Debug)]
struct ScrollBoxAdapter;

impl CatalogComponentAdapter for ScrollBoxAdapter {
    fn component_type(&self) -> &str {
        "ScrollBox"
    }

    fn is_fixed_slot(&self) -> bool {
        true
    }

    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "ScrollBox requires one child",
            )
        })?;
        Ok(Content::new(
            id,
            ScrollContent::new(ScrollArea::default(), child).scrollbar(true),
        ))
    }

    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if content.component::<ScrollContent>().is_some() {
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

/// Authorized `rendererOrAgent` function in `ops/v1` demonstrating allowed `callRendererFunction`.
#[derive(Debug)]
struct FormatMetricFn;

impl CatalogFunctionAdapter for FormatMetricFn {
    fn name(&self) -> &str {
        "formatMetric"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy {
            callers: CallerScope::LocalOrRemote,
            activation_required: false,
        }
    }

    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .and_then(DynamicValue::as_f64)
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::ExpressionFailed,
                    "formatMetric requires finite numeric 'value'",
                )
            })?;
        let decimals = args
            .get("decimals")
            .and_then(DynamicValue::as_f64)
            .map(|d| d.round().clamp(0.0, 6.0) as usize)
            .unwrap_or(2);
        let negative = value.is_sign_negative() && value != 0.0;
        let abs = value.abs();
        let formatted = format!("{abs:.decimals$}");
        let (int_part, frac_part) = formatted
            .split_once('.')
            .map_or((formatted.as_str(), None), |(i, f)| (i, Some(f)));
        let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3);
        for (idx, ch) in int_part.chars().rev().enumerate() {
            if idx > 0 && idx.is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        let int_grouped: String = grouped.chars().rev().collect();
        let mut out = if negative {
            format!("-{int_grouped}")
        } else {
            int_grouped
        };
        if let Some(frac) = frac_part {
            out.push('.');
            out.push_str(frac);
        }
        Ok(DynamicValue::String(out))
    }
}

pub fn ops_catalog_definition() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": OPS_CATALOG_ID,
        "protocolVersion": A2UI_PROTOCOL_VERSION,
        "catalogId": OPS_CATALOG_ID,
        "title": "Ops Domain v1 Catalog",
        "components": {
            "OpsStatusBadge": {
                "type": "object",
                "properties": {
                    "component": { "const": "OpsStatusBadge" },
                    "label": { "$ref": "common_types.json#/$defs/DynamicString" }
                },
                "required": ["component", "label"]
            },
            "ScrollBox": {
                "type": "object",
                "properties": {
                    "component": { "const": "ScrollBox" },
                    "child": { "$ref": "common_types.json#/$defs/Child" }
                },
                "required": ["component", "child"]
            }
        },
        "functions": {
            "verifyAsset": {
                "type": "object",
                "returnType": "object",
                "allowedCallers": "rendererOrAgent",
                "properties": {
                    "@call": { "const": "verifyAsset" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "assetId": { "$ref": "common_types.json#/$defs/DynamicString" }
                        },
                        "required": ["assetId"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            },
            "formatMetric": {
                "type": "object",
                "returnType": "string",
                "allowedCallers": "rendererOrAgent",
                "properties": {
                    "@call": { "const": "formatMetric" },
                    "args": {
                        "type": "object",
                        "properties": {
                            "value": { "$ref": "common_types.json#/$defs/DynamicNumber" },
                            "decimals": { "$ref": "common_types.json#/$defs/DynamicNumber" }
                        },
                        "required": ["value"],
                        "unevaluatedProperties": false
                    }
                },
                "required": ["@call", "args"]
            }
        }
    })
}

/// Assemble `basic-core-v1` together with the custom `ops/v1` domain catalog using custom host ports.
pub fn assemble_consumer_with_ports(
    config: A2uiConfig,
    ports: BasicCatalogHostPorts,
) -> anyhow::Result<BasicCoreAssembly> {
    let blocked_urls = std::sync::Arc::clone(&ports.blocked_urls);
    let basic_cat = build_basic_core_v1_catalog(&ports)
        .map_err(|e| anyhow::anyhow!("build basic-core-v1 catalog: {e}"))?;

    let mut ops_cat = LocalCatalog::new(OPS_CATALOG_ID, A2UI_PROTOCOL_VERSION);
    ops_cat.register_component(OpsStatusBadgeAdapter);
    ops_cat.register_component(ScrollBoxAdapter);
    ops_cat
        .register_function(FormatMetricFn)
        .map_err(|e| anyhow::anyhow!("register formatMetric: {e}"))?;
    // `verifyAsset` is declared in `ops_catalog_definition()` with `allowedCallers: "rendererOrAgent"`
    // and intentionally omitted from local execution so `#571` emits `callAgentFunction`.

    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(basic_cat)
        .map_err(|e| anyhow::anyhow!("register basic-core-v1: {e}"))?;
    registry
        .register_catalog(ops_cat)
        .map_err(|e| anyhow::anyhow!("register ops/v1: {e}"))?;

    let mut adapter = tekes_ui_a2ui::A2uiAdapter::new(config);
    adapter
        .register_catalog_metadata(validate_catalog_definition(
            &basic_core_v1_catalog_definition(),
        )?)
        .map_err(|e| anyhow::anyhow!("register basic-core-v1 metadata: {e}"))?;
    adapter
        .register_catalog_metadata(validate_catalog_definition(&ops_catalog_definition())?)
        .map_err(|e| anyhow::anyhow!("register ops/v1 metadata: {e}"))?;

    Ok(BasicCoreAssembly {
        adapter,
        runtime: DynamicRuntime::new(registry, ResourceQuota::default()),
        blocked_urls,
    })
}

/// Assemble `basic-core-v1` together with the custom `ops/v1` domain catalog.
pub fn assemble_consumer(config: A2uiConfig) -> anyhow::Result<BasicCoreAssembly> {
    assemble_consumer_with_ports(config, BasicCatalogHostPorts::default())
}

pub fn default_strict_config() -> A2uiConfig {
    A2uiConfig {
        validation_mode: A2uiValidationMode::Strict,
        ..A2uiConfig::default()
    }
}

/// Flow A ticket form matching `docs/design/dynamic-ui.md` §11 with `BASIC_CORE_V1_CATALOG_ID`.
pub fn flow_a_ticket_create_json(catalog_id: &str) -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": TICKET_SURFACE_ID,
            "catalogId": catalog_id,
            "sendDataModel": true,
            "dataModel": {
                "ticket": {
                    "summary": "",
                    "priority": ["normal"],
                    "urgent": false
                }
            },
            "components": [
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["summary_input", "priority_picker", "urgent_check", "submit_btn"]
                },
                {
                    "id": "summary_input",
                    "component": "TextField",
                    "label": "工单摘要",
                    "placeholder": "简述问题现象",
                    "variant": "shortText",
                    "value": { "@path": "/ticket/summary" },
                    "@accessibility": {
                        "label": "工单摘要",
                        "description": "必填项，提交前会进行非空校验"
                    },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "required",
                                "args": { "value": { "@path": "/ticket/summary" } }
                            },
                            "message": "请填写工单摘要。"
                        }
                    ]
                },
                {
                    "id": "priority_picker",
                    "component": "ChoicePicker",
                    "label": "优先级",
                    "variant": "mutuallyExclusive",
                    "displayStyle": "checkbox",
                    "options": [
                        { "label": "普通", "value": "normal" },
                        { "label": "高", "value": "high" }
                    ],
                    "value": { "@path": "/ticket/priority" }
                },
                {
                    "id": "urgent_check",
                    "component": "CheckBox",
                    "label": "标记为加急处理",
                    "value": { "@path": "/ticket/urgent" }
                },
                {
                    "id": "submit_label",
                    "component": "Text",
                    "text": "提交工单"
                },
                {
                    "id": "submit_btn",
                    "component": "Button",
                    "child": "submit_label",
                    "variant": "primary",
                    "action": {
                        "event": {
                            "name": "submitTicket",
                            "userMessage": "提交工单",
                            "context": {
                                "summary": { "@path": "/ticket/summary" },
                                "priority": { "@path": "/ticket/priority" },
                                "urgent": { "@path": "/ticket/urgent" }
                            }
                        }
                    },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "required",
                                "args": { "value": { "@path": "/ticket/summary" } }
                            },
                            "message": "提交前需填写摘要。"
                        }
                    ]
                }
            ]
        }
    })
}

pub fn flow_a_update_priority_json() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "updateDataModel": {
            "surfaceId": TICKET_SURFACE_ID,
            "path": "/ticket/priority",
            "value": ["high"]
        }
    })
}

pub fn flow_a_delete_json() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "deleteSurface": {
            "surfaceId": TICKET_SURFACE_ID
        }
    })
}

/// Flow B: reactive remote `verifyAsset` RPC + `callRendererFunction` permission enforcement.
pub fn flow_b_create_json() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": RPC_SURFACE_ID,
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "dataModel": {
                "assetId": "AST_42"
            },
            "components": [
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["asset_status"]
                },
                {
                    "id": "asset_status",
                    "component": "Text",
                    "text": {
                        "@call": "verifyAsset",
                        "catalogId": OPS_CATALOG_ID,
                        "args": { "assetId": { "@path": "/assetId" } }
                    }
                }
            ]
        }
    })
}

pub fn flow_b_call_renderer_bad_open_url() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "callRendererFunction": {
            "functionCallId": "rpc_bad_open_01",
            "callFunction": {
                "@call": "openUrl",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "args": { "url": "https://example.com" }
            }
        }
    })
}

pub fn flow_b_call_renderer_format_number() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "callRendererFunction": {
            "surfaceId": RPC_SURFACE_ID,
            "functionCallId": "rpc_fmt_01",
            "callFunction": {
                "@call": "formatNumber",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "args": { "value": 1234.5, "decimals": 2 }
            }
        }
    })
}

pub fn flow_b_call_renderer_ops_format_metric() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "callRendererFunction": {
            "surfaceId": RPC_SURFACE_ID,
            "functionCallId": "rpc_ops_fmt_01",
            "callFunction": {
                "@call": "formatMetric",
                "catalogId": OPS_CATALOG_ID,
                "args": { "value": 1234.5, "decimals": 2 }
            }
        }
    })
}

/// Flow C: multi-catalog (`basic-core-v1` + `ops/v1` `OpsStatusBadge`) + `${@index(offset: 1)}`.
pub fn flow_c_ops_board_json(catalog_id: &str) -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": OPS_SURFACE_ID,
            "catalogId": catalog_id,
            "dataModel": {
                "header": "待办巡检",
                "items": [
                    { "title": "检查主题带通" },
                    { "title": "核验焦点显露" }
                ]
            },
            "components": [
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["board_title", "task_list", "status_badge"]
                },
                {
                    "id": "board_title",
                    "component": "Text",
                    "variant": "h2",
                    "text": { "@path": "/header" }
                },
                {
                    "id": "task_list",
                    "component": "List",
                    "direction": "vertical",
                    "children": {
                        "componentId": "task_row_tpl",
                        "path": "/items"
                    }
                },
                {
                    "id": "task_row_tpl",
                    "component": "Row",
                    "children": ["task_idx", "task_title"]
                },
                {
                    "id": "task_idx",
                    "component": "Text",
                    "variant": "caption",
                    "text": {
                        "@call": "formatString",
                        "args": { "value": "#${@index(offset: 1)}" }
                    }
                },
                {
                    "id": "task_title",
                    "component": "Text",
                    "text": { "@path": "title" }
                },
                {
                    "id": "status_badge",
                    "component": "OpsStatusBadge",
                    "@catalogId": OPS_CATALOG_ID,
                    "label": "在线"
                }
            ]
        }
    })
}

/// Ordered §11 examples. Only each record's payload goes to the named offline schema.
pub fn official_target_frames() -> anyhow::Result<Vec<Value>> {
    use anyhow::Context;
    include_str!("../fixtures/official-target.jsonl")
        .lines()
        .enumerate()
        .map(|(i, line)| {
            serde_json::from_str(line)
                .with_context(|| format!("official-target.jsonl line {}", i + 1))
        })
        .collect()
}

/// Only these agent requests are rejection probes. Capabilities, outbound messages
/// and responses are never replayed as unsolicited input to the subset runtime.
pub fn official_target_fixtures() -> Vec<(&'static str, Value)> {
    let frames = official_target_frames().expect("embedded §11 fixtures");
    [
        ("flow_a_official_target", 2),
        ("flow_b_official_call_open_url", 9),
        ("flow_c_official_target", 13),
    ]
    .into_iter()
    .map(|(name, index)| (name, frames[index]["payload"].clone()))
    .collect()
}

/// Calm Gold7 showcase ticket form (`SceneKind::{Form, FormFocused, FormValid}`).
///
/// Keeps the initial untouched empty input free of harsh red error borders while
/// `submit_btn` remains strictly disabled until a non-empty summary is entered.
pub fn showcase_ticket_form_json() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": TICKET_SURFACE_ID,
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "sendDataModel": true,
            "dataModel": {
                "ticket": {
                    "summary": "",
                    "priority": ["normal"],
                    "urgent": false,
                    "touched": false,
                    "feedback": "尚未提交；填写工单摘要后点击“提交工单”。"
                }
            },
            "components": [
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["form_heading", "form_caption", "form_card"]
                },
                {
                    "id": "form_heading",
                    "component": "Text",
                    "variant": "h2",
                    "text": "工单提报（A2UI 1.0）"
                },
                {
                    "id": "form_caption",
                    "component": "Text",
                    "variant": "caption",
                    "text": "目录：basic-core-v1 · 填写摘要后即可启用提交"
                },
                {
                    "id": "form_card",
                    "component": "Card",
                    "child": "form_col"
                },
                {
                    "id": "form_col",
                    "component": "Column",
                    "children": ["summary_input", "priority_picker", "urgent_check", "submit_btn", "submit_feedback"]
                },
                {
                    "id": "summary_input",
                    "component": "TextField",
                    "label": "工单摘要",
                    "placeholder": "简述问题现象",
                    "variant": "shortText",
                    "value": { "@path": "/ticket/summary" },
                    "@accessibility": {
                        "label": "工单摘要",
                        "description": "必填项，提交前会进行非空校验"
                    },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "or",
                                "args": {
                                    "values": [
                                        {
                                            "@call": "not",
                                            "args": { "value": { "@path": "/ticket/touched" } }
                                        },
                                        {
                                            "@call": "required",
                                            "args": { "value": { "@path": "/ticket/summary" } }
                                        }
                                    ]
                                }
                            },
                            "message": "请填写工单摘要。"
                        }
                    ]
                },
                {
                    "id": "priority_picker",
                    "component": "ChoicePicker",
                    "label": "优先级",
                    "variant": "mutuallyExclusive",
                    "displayStyle": "checkbox",
                    "options": [
                        { "label": "普通", "value": "normal" },
                        { "label": "高", "value": "high" }
                    ],
                    "value": { "@path": "/ticket/priority" }
                },
                {
                    "id": "urgent_check",
                    "component": "CheckBox",
                    "label": "标记为加急处理",
                    "value": { "@path": "/ticket/urgent" }
                },
                {
                    "id": "submit_label",
                    "component": "Text",
                    "text": "提交工单"
                },
                {
                    "id": "submit_btn",
                    "component": "Button",
                    "child": "submit_label",
                    "variant": "primary",
                    "action": {
                        "event": {
                            "name": "submitTicket",
                            "userMessage": "提交工单",
                            "context": {
                                "summary": { "@path": "/ticket/summary" },
                                "priority": { "@path": "/ticket/priority" },
                                "urgent": { "@path": "/ticket/urgent" }
                            }
                        }
                    },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "required",
                                "args": { "value": { "@path": "/ticket/summary" } }
                            },
                            "message": "提交前需填写摘要。"
                        }
                    ]
                },
                {
                    "id": "submit_feedback",
                    "component": "Text",
                    "variant": "caption",
                    "text": { "@path": "/ticket/feedback" }
                }
            ]
        }
    })
}

/// Bitmap media boundary showcase demonstrating one host-registered `BitmapImageLease`
/// alongside one URL-policy-blocked SVG placeholder.
pub fn image_showcase_json() -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": IMAGE_SURFACE_ID,
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["img_heading", "img_row"]
                },
                {
                    "id": "img_heading",
                    "component": "Text",
                    "variant": "h2",
                    "text": "位图与媒体边界（A2UI 1.0）"
                },
                {
                    "id": "img_row",
                    "component": "Row",
                    "justify": "start",
                    "align": "start",
                    "children": ["ready_card", "blocked_card"]
                },
                {
                    "id": "ready_card",
                    "component": "Card",
                    "child": "ready_col"
                },
                {
                    "id": "ready_col",
                    "component": "Column",
                    "children": ["preview_img", "ready_caption"]
                },
                {
                    "id": "preview_img",
                    "component": "Image",
                    "url": IMAGE_PREVIEW_URL,
                    "variant": "smallFeature",
                    "fit": "cover",
                    "description": "宿主注册 64×64 位图租约"
                },
                {
                    "id": "ready_caption",
                    "component": "Text",
                    "variant": "caption",
                    "text": "已绑定宿主位图租约（64×64 cover）"
                },
                {
                    "id": "blocked_card",
                    "component": "Card",
                    "child": "blocked_col"
                },
                {
                    "id": "blocked_col",
                    "component": "Column",
                    "children": ["blocked_img", "blocked_caption"]
                },
                {
                    "id": "blocked_img",
                    "component": "Image",
                    "url": IMAGE_BLOCKED_URL,
                    "variant": "smallFeature",
                    "fit": "contain",
                    "description": "被 URL 策略拦截的 SVG 资源"
                },
                {
                    "id": "blocked_caption",
                    "component": "Text",
                    "variant": "caption",
                    "text": "URL 策略拦截（占位框，零自主 I/O）"
                }
            ]
        }
    })
}

fn summarize_error_receipt(raw: &str) -> (String, String) {
    let parsed: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let err = &parsed["error"];
    let code = err["code"].as_str().unwrap_or("UNKNOWN");
    let path = err["path"].as_str().unwrap_or("-");
    (code.to_owned(), path.to_owned())
}

/// Apply visible ticket submission feedback through a real `updateDataModel` message
/// whenever outbound frames contain a `submitTicket` action.
pub fn apply_ticket_outbound_feedback(
    asm: &mut BasicCoreAssembly,
    session: &SessionId,
    surface_id: &str,
    frames: &[String],
) {
    for frame in frames {
        let Ok(v) = serde_json::from_str::<Value>(frame) else {
            continue;
        };
        let action = &v["action"];
        if action["name"].as_str() != Some("submitTicket") {
            continue;
        }
        let summary = action["context"]["summary"].as_str().unwrap_or("");
        let priority = action["context"]["priority"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .unwrap_or("normal");
        let urgent = action["context"]["urgent"].as_bool().unwrap_or(false);
        let feedback = if urgent {
            format!("已提交工单：{summary}（优先级：{priority}，加急）")
        } else {
            format!("已提交工单：{summary}（优先级：{priority}）")
        };
        let _ = asm.adapter.process_json(
            &mut asm.runtime,
            session,
            &json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": surface_id,
                    "path": "/ticket/touched",
                    "value": true
                }
            })
            .to_string(),
        );
        let _ = asm.adapter.process_json(
            &mut asm.runtime,
            session,
            &json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": surface_id,
                    "path": "/ticket/feedback",
                    "value": feedback
                }
            })
            .to_string(),
        );
    }
}

pub const LAYOUT_SURFACE_ID: &str = "ticket_notes";

/// Send full definitions for the changed nodes only. The fields keep their IDs and bindings.
fn note_components(plan_wide: bool) -> [Value; 4] {
    let (label, event) = if plan_wide {
        ("加宽问题描述", "expandProblem")
    } else {
        ("加宽处理方案", "expandPlan")
    };
    [
        json!({
            "id": "problem", "component": "TextField", "label": "问题描述",
            "variant": "longText", "value": {"@path": "/problem"},
            "placeholder": "记录复现步骤", "weight": if plan_wide { 1 } else { 2 }
        }),
        json!({
            "id": "plan", "component": "TextField", "label": "处理方案",
            "variant": "longText", "value": {"@path": "/plan"},
            "placeholder": "填写下一步安排", "weight": if plan_wide { 2 } else { 1 }
        }),
        json!({"id": "expand_label", "component": "Text", "text": label}),
        json!({
            "id": "expand", "component": "Button", "child": "expand_label",
            "@accessibility": {"label": label},
            "action": {"event": {"name": event, "userMessage": label}}
        }),
    ]
}

pub fn layout_showcase_json() -> Value {
    let mut components = vec![
        json!({"id":"root", "component":"Column", "children":["heading","ticket"]}),
        json!({"id":"heading", "component":"Text", "variant":"h2", "text":"工单处理记录"}),
        json!({"id":"ticket", "component":"Card", "child":"body"}),
        json!({"id":"body", "component":"Column", "children":["title","details","line","notes","tools"]}),
        json!({"id":"title", "component":"Text", "variant":"h3", "text":"导出报表时下载中断"}),
        json!({"id":"details", "component":"Row", "justify":"spaceEvenly", "children":["number","owner","due"]}),
        json!({"id":"number", "component":"Text", "variant":"caption", "text":"工单 #1842"}),
        json!({"id":"owner", "component":"Text", "variant":"caption", "text":"负责人 林澄"}),
        json!({"id":"due", "component":"Text", "variant":"caption", "text":"今日 17:00 前"}),
        json!({"id":"line", "component":"Divider"}),
        json!({"id":"notes", "component":"Row", "children":["problem","plan"]}),
        json!({"id":"tools", "component":"Row", "justify":"end", "children":["expand"]}),
    ];
    components.extend(note_components(false));
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": LAYOUT_SURFACE_ID,
            "catalogId": tekes_ui_a2ui::BASIC_CORE_V2_CATALOG_ID,
            "dataModel": {"problem": "导出月报时，下载到一半就中断。", "plan": ""},
            "components": components
        }
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn apply_layout_feedback(
    asm: &mut BasicCoreAssembly,
    session: &SessionId,
    frames: &[String],
) -> Vec<String> {
    let mut errors = Vec::new();
    for frame in frames {
        let Ok(message) = serde_json::from_str::<Value>(frame) else {
            continue;
        };
        let plan_wide = match message["action"]["name"].as_str() {
            Some("expandPlan") => true,
            Some("expandProblem") => false,
            _ => continue,
        };
        errors.extend(
            asm.adapter.process_json(
                &mut asm.runtime,
                session,
                &json!({
                    "version": A2UI_PROTOCOL_VERSION,
                    "updateComponents": {
                        "surfaceId": LAYOUT_SURFACE_ID,
                        "components": note_components(plan_wide)
                    }
                })
                .to_string(),
            ),
        );
    }
    errors
}

/// Load one of the live showcase scenes (all rendered through real A2UI + `tekes-ui-controls`).
/// For `SceneKind::Error`, real negative messages are sent through `adapter.process_json` and their
/// actual outbound error `code`/`path` receipts are bound into concise Gold7 diagnostics.
pub fn mount_scene(
    asm: &mut BasicCoreAssembly,
    session: &SessionId,
    scene: SceneKind,
) -> anyhow::Result<String> {
    match scene {
        SceneKind::Form | SceneKind::FormFocused | SceneKind::FormValid => {
            let out = asm.adapter.process_json(
                &mut asm.runtime,
                session,
                &showcase_ticket_form_json().to_string(),
            );
            anyhow::ensure!(out.is_empty(), "Form scene errors: {out:?}");
            Ok(TICKET_SURFACE_ID.to_owned())
        }
        SceneKind::Layout => {
            let out = asm.adapter.process_json(
                &mut asm.runtime,
                session,
                &layout_showcase_json().to_string(),
            );
            anyhow::ensure!(out.is_empty(), "Layout scene errors: {out:?}");
            Ok(LAYOUT_SURFACE_ID.to_owned())
        }
        SceneKind::List => {
            let out = asm.adapter.process_json(
                &mut asm.runtime,
                session,
                &flow_c_ops_board_json(BASIC_CORE_V1_CATALOG_ID).to_string(),
            );
            anyhow::ensure!(out.is_empty(), "List scene errors: {out:?}");
            Ok(OPS_SURFACE_ID.to_owned())
        }
        SceneKind::Image => {
            let out = asm.adapter.process_json(
                &mut asm.runtime,
                session,
                &image_showcase_json().to_string(),
            );
            anyhow::ensure!(out.is_empty(), "Image scene errors: {out:?}");
            Ok(IMAGE_SURFACE_ID.to_owned())
        }
        SceneKind::Error => {
            let mut bad_obscured = flow_a_ticket_create_json(BASIC_CORE_V1_CATALOG_ID);
            bad_obscured["createSurface"]["components"][1]["variant"] = json!("obscured");
            let err_obscured =
                asm.adapter
                    .process_json(&mut asm.runtime, session, &bad_obscured.to_string());
            anyhow::ensure!(
                err_obscured.len() == 1,
                "expected real obscured rejection receipt"
            );

            let bad_text = json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "bad_text_probe",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [{ "id": "root", "component": "Text", "text": 42 }]
                }
            });
            let err_text =
                asm.adapter
                    .process_json(&mut asm.runtime, session, &bad_text.to_string());
            anyhow::ensure!(
                err_text.len() == 1,
                "expected real Text.text validation error receipt"
            );

            let (obs_code, obs_path) = summarize_error_receipt(&err_obscured[0]);
            let (txt_code, txt_path) = summarize_error_receipt(&err_text[0]);

            let surface = json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": ERROR_SURFACE_ID,
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "dataModel": {
                        "emptyNotice": "暂无巡检任务（真实空列表态）",
                        "items": [],
                        "errObscuredSummary": "已拦截不安全的密码明文降级（TextField.variant=obscured 暂不支持）",
                        "errObscuredDiag": format!("诊断码：{obs_code} · 路径：{obs_path}"),
                        "errValidationSummary": "已拦截类型不匹配的组件属性（Text.text 必须为字符串）",
                        "errValidationDiag": format!("诊断码：{txt_code} · 路径：{txt_path}")
                    },
                    "components": [
                        {
                            "id": "root",
                            "component": "Column",
                            "children": ["empty_card", "error_card"]
                        },
                        {
                            "id": "empty_card",
                            "component": "Card",
                            "child": "empty_col"
                        },
                        {
                            "id": "empty_col",
                            "component": "Column",
                            "children": ["empty_heading", "empty_title", "empty_list"]
                        },
                        {
                            "id": "empty_heading",
                            "component": "Text",
                            "variant": "h2",
                            "text": "空态展示"
                        },
                        {
                            "id": "empty_title",
                            "component": "Text",
                            "text": { "@path": "/emptyNotice" }
                        },
                        {
                            "id": "empty_list",
                            "component": "List",
                            "direction": "vertical",
                            "children": {
                                "componentId": "empty_row_tpl",
                                "path": "/items"
                            }
                        },
                        {
                            "id": "empty_row_tpl",
                            "component": "Text",
                            "text": { "@path": "title" }
                        },
                        {
                            "id": "error_card",
                            "component": "Card",
                            "child": "error_col"
                        },
                        {
                            "id": "error_col",
                            "component": "Column",
                            "children": [
                                "err_heading",
                                "err_obscured_text",
                                "err_obscured_diag",
                                "err_divider",
                                "err_val_text",
                                "err_val_diag"
                            ]
                        },
                        {
                            "id": "err_heading",
                            "component": "Text",
                            "variant": "h2",
                            "text": "安全与校验拦截"
                        },
                        {
                            "id": "err_obscured_text",
                            "component": "Text",
                            "text": { "@path": "/errObscuredSummary" }
                        },
                        {
                            "id": "err_obscured_diag",
                            "component": "Text",
                            "variant": "caption",
                            "text": { "@path": "/errObscuredDiag" }
                        },
                        {
                            "id": "err_divider",
                            "component": "Divider",
                            "axis": "horizontal"
                        },
                        {
                            "id": "err_val_text",
                            "component": "Text",
                            "text": { "@path": "/errValidationSummary" }
                        },
                        {
                            "id": "err_val_diag",
                            "component": "Text",
                            "variant": "caption",
                            "text": { "@path": "/errValidationDiag" }
                        }
                    ]
                }
            });
            let out = asm
                .adapter
                .process_json(&mut asm.runtime, session, &surface.to_string());
            anyhow::ensure!(out.is_empty(), "Error scene errors: {out:?}");
            Ok(ERROR_SURFACE_ID.to_owned())
        }
    }
}
