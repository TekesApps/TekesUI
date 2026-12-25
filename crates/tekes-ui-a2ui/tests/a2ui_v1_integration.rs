//! End-to-end A2UI v1.0 adapter integration, schema conformance, and negative security tests.
//!
//! Connects `tekes-ui-a2ui` directly to real `#571 DynamicRuntime` and real `ContentHost`
//! controls. All full Basic Catalog ID fixtures are explicitly marked as target-form
//! test fixtures; default capability negotiation strictly advertises `BASIC_CORE_V1_CATALOG_ID`.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, A2uiAdapter, A2uiConfig, A2uiError, A2uiErrorCode, A2uiErrorPayload,
    A2uiValidationMode, AgentCapabilities, AgentCapabilitiesV1, BASIC_CORE_V1_CATALOG_ID,
    CompiledA2uiRegex, ErrorTarget, MAX_REGEX_INPUT_CODE_POINTS, OFFICIAL_BASIC_CATALOG_ID,
    basic_core_v1_catalog_definition, build_renderer_capabilities, coerce_check_result,
    coerce_dynamic_boolean, evaluate_format_string, is_single_at_reserved_key, is_valid_uax31,
    register_basic_v1_functions, unescape_literal_object, validate_catalog_definition,
    validate_component_name, validate_extension_key, validate_media_url, validate_navigation_url,
};
use tekes_ui_controls::composition::{
    Button, ComponentId, Content, ContentEvent, StackContent, TextContent,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{
    AbsolutePath, BuildContext, CatalogComponentAdapter, CatalogFunctionAdapter, CatalogId,
    DataStore, DynamicRuntime, DynamicValue, EvalScope, FunctionEvalContext, InvocationPolicy,
    LocalCatalog, LocalCatalogRegistry, NodeKey, ResourceQuota, RuntimeError, RuntimeErrorKind,
    SessionId, SurfaceGeneration, SurfaceInstanceKey, UpdateOutcome, UrlOpenerPolicy,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

// ---------------------------------------------------------------------------
// Minimal real ContentHost test harness
// ---------------------------------------------------------------------------

struct CpuTextHost;

impl TextSurfaceTextRenderer for CpuTextHost {
    fn push_visible(
        &mut self,
        _scene: &mut Scene,
        _paragraph: &Paragraph,
        _origin: Point,
        _color: Rgba,
        _clip: Rect,
    ) {
    }
}

impl TextSurfaceHost for CpuTextHost {
    fn shape_surface(
        &mut self,
        text: &str,
        _role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let len = text.encode_utf16().count();
        let width = (len as f64 * 8.0).max(8.0);
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..len,
                bytes: 0..text.len(),
                ascent: 14.0,
                descent: 4.0,
                leading: 0.0,
                height: 20.0,
                top: 0.0,
                baseline_y: 14.0,
                width,
                width_trimmed: width,
                runs: Vec::new(),
                carets: (0..=len).map(|i| (i, i as f64 * 8.0)).collect(),
                graphemes: Vec::new(),
                has_newline: false,
            }],
            width,
            height: 20.0,
            default_line_height: 20.0,
            fonts: Vec::new(),
            utf16_len: len,
        })
    }
}

impl ButtonTextRenderer for CpuTextHost {
    fn measure(&mut self, text: &str, _role: proposal::TextRole, max_width: f32) -> Size {
        Size::new((text.len() as f32 * 8.0).min(max_width).max(16.0), 20.0)
    }
    fn draw(
        &mut self,
        _scene: &mut Scene,
        _text: &str,
        _role: proposal::TextRole,
        _rect: Rect,
        _align: ButtonTextAlign,
        _color: Rgba,
    ) {
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
}

#[derive(Debug)]
struct TestCol;
impl CatalogComponentAdapter for TestCol {
    fn component_type(&self) -> &str {
        "Column"
    }
    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        Ok(Content::new(id, StackContent::vertical(4.0, children)))
    }
    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        _content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct TestCard;
impl CatalogComponentAdapter for TestCard {
    fn component_type(&self) -> &str {
        "Card"
    }
    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        Ok(Content::new(id, StackContent::vertical(4.0, children)))
    }
    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        _content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct TestText;
impl CatalogComponentAdapter for TestText {
    fn component_type(&self) -> &str {
        "Text"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let s = match ctx.props.get("text") {
            Some(DynamicValue::String(s)) => s.clone(),
            Some(DynamicValue::Number(n)) => format!("{n}"),
            Some(DynamicValue::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        Ok(Content::new(id, TextContent::new(s)))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(t) = content.component_mut::<TextContent>() {
            let s = match ctx.props.get("text") {
                Some(DynamicValue::String(s)) => s.clone(),
                Some(DynamicValue::Number(n)) => format!("{n}"),
                Some(DynamicValue::Bool(b)) => b.to_string(),
                _ => String::new(),
            };
            t.set_text(s);
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct TestButton(&'static str);
impl CatalogComponentAdapter for TestButton {
    fn component_type(&self) -> &str {
        self.0
    }
    fn is_interactive(&self) -> bool {
        true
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
            .unwrap_or("Go");
        let disabled = ctx.checks.iter().any(|c| !c.valid);
        Ok(Content::new(id, Button::new(label).with_disabled(disabled)))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(b) = content.component_mut::<Button>() {
            b.set_disabled(ctx.checks.iter().any(|c| !c.valid));
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct TestImage;
impl CatalogComponentAdapter for TestImage {
    fn component_type(&self) -> &str {
        "Image"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let url = ctx
            .props
            .get("url")
            .and_then(DynamicValue::as_str)
            .unwrap_or("");
        Ok(Content::new(id, TextContent::new(url)))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(t) = content.component_mut::<TextContent>() {
            let url = ctx
                .props
                .get("url")
                .and_then(DynamicValue::as_str)
                .unwrap_or("");
            t.set_text(url);
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug, Default)]
struct RecordingUrlPolicy {
    opened: Vec<String>,
    allow: bool,
}

impl UrlOpenerPolicy for RecordingUrlPolicy {
    fn authorize_and_open(&mut self, url: &str, user_activated: bool) -> Result<(), RuntimeError> {
        if !user_activated {
            return Err(RuntimeError::new(
                RuntimeErrorKind::UserActivationRequired,
                "user activation required",
            ));
        }
        if !self.allow {
            return Err(RuntimeError::new(
                RuntimeErrorKind::HostPolicyRejected,
                "denied by policy",
            ));
        }
        self.opened.push(url.to_owned());
        Ok(())
    }
}

#[derive(Debug)]
struct SharedPingFn;
impl CatalogFunctionAdapter for SharedPingFn {
    fn name(&self) -> &str {
        "ping"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_or_remote()
    }
    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        if let Some(value) = args.get("echo") {
            return Ok(value.clone());
        }
        let p = AbsolutePath::parse("/secret")?;
        Ok(ctx.data.get(&p).cloned().unwrap_or(DynamicValue::Null))
    }
}

#[derive(Debug)]
struct SharedVoidFn;
impl CatalogFunctionAdapter for SharedVoidFn {
    fn name(&self) -> &str {
        "notify"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_or_remote()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        Ok(DynamicValue::Null)
    }
}

const CUSTOM_CATALOG_ID: &str = "https://tekes.example/a2ui/custom-v1/catalog.json";

fn setup_adapter_and_runtime(
    config: A2uiConfig,
) -> (
    A2uiAdapter,
    DynamicRuntime,
    Arc<Mutex<Vec<tekes_ui_a2ui::UrlBlockedDiagnostic>>>,
) {
    let blocked = Arc::new(Mutex::new(Vec::new()));
    let opener: Arc<Mutex<Box<dyn UrlOpenerPolicy + Send>>> =
        Arc::new(Mutex::new(Box::new(RecordingUrlPolicy {
            opened: Vec::new(),
            allow: true,
        })));

    let mut core_cat = LocalCatalog::new(BASIC_CORE_V1_CATALOG_ID, "1.0");
    core_cat.register_component(TestCol);
    core_cat.register_component(TestCard);
    core_cat.register_component(TestText);
    core_cat.register_component(TestButton("Button"));
    core_cat.register_component(TestImage);
    register_basic_v1_functions(&mut core_cat, opener, Arc::clone(&blocked), "en-US").unwrap();
    core_cat.register_function(SharedPingFn).unwrap();
    core_cat.register_function(SharedVoidFn).unwrap();

    let mut custom_cat = LocalCatalog::new(CUSTOM_CATALOG_ID, "1.0");
    custom_cat.register_component(TestButton("CustomAction"));

    let mut reg = LocalCatalogRegistry::new();
    reg.register_catalog(core_cat).unwrap();
    reg.register_catalog(custom_cat).unwrap();

    let runtime = DynamicRuntime::new(reg, ResourceQuota::default());

    let mut adapter = A2uiAdapter::new(config);
    let mut core_def = basic_core_v1_catalog_definition();
    core_def["functions"]["remoteLookup"] = json!({
        "type": "object",
        "properties": {
            "@call": { "const": "remoteLookup" },
            "args": {
                "type": "object",
                "properties": { "k": { "type": "string" }, "limit": { "type":"integer", "default": 5 } },
                "required": ["k"],
                "unevaluatedProperties": false
            }
        },
        "required": ["@call", "args"],
        "returnType": "string",
        "allowedCallers": "rendererOrAgent"
    });
    core_def["functions"]["ping"] = json!({
        "type": "object",
        "properties": { "@call": { "const": "ping" }, "args": { "type": "object" } },
        "required": ["@call"],
        "returnType": "any",
        "allowedCallers": "rendererOrAgent"
    });
    core_def["functions"]["notify"] = json!({
        "type": "object",
        "properties": { "@call": { "const": "notify" }, "args": { "type": "object" } },
        "required": ["@call"],
        "returnType": "void",
        "allowedCallers": "rendererOrAgent"
    });
    core_def["functions"]["agentSecret"] = json!({
        "type": "object",
        "properties": { "@call": { "const": "agentSecret" }, "args": { "type": "object" } },
        "required": ["@call"],
        "returnType": "string",
        "allowedCallers": "agentOnly"
    });
    core_def["components"]["Card"]["allowedParents"] = json!(["Surface", "Column"]);
    core_def["components"]["Card"]["allowedChildren"] = json!(["Column", "Text"]);
    let core_meta = validate_catalog_definition(&core_def).unwrap();
    adapter.register_catalog_metadata(core_meta).unwrap();

    let custom_def = json!({
        "protocolVersion": "1.0",
        "catalogId": CUSTOM_CATALOG_ID,
        "components": {
            "CustomAction": {
                "type": "object",
                "properties": {
                    "component": { "const": "CustomAction" },
                    "label": { "$ref": "common_types.json#/$defs/DynamicString" },
                    "action": { "$ref": "common_types.json#/$defs/Action" }
                },
                "required": ["component", "label", "action"]
            }
        },
        "functions": {}
    });
    let custom_meta = validate_catalog_definition(&custom_def).unwrap();
    adapter.register_catalog_metadata(custom_meta).unwrap();

    (adapter, runtime, blocked)
}

fn assert_valid_error_envelope(v: &Value, expected_code: A2uiErrorCode) {
    assert_eq!(v["version"], A2UI_PROTOCOL_VERSION);
    let err = v["error"].as_object().expect("error object");
    assert_eq!(err["code"], expected_code.as_str());
    assert!(err["message"].as_str().is_some_and(|s| !s.is_empty()));
    if expected_code.is_validation_code() {
        assert!(err.contains_key("surfaceId"));
        assert!(err.contains_key("path"));
        assert!(!err.contains_key("functionCallId"));
    } else {
        let has_surf = err.contains_key("surfaceId");
        let has_call = err.contains_key("functionCallId");
        assert_ne!(
            has_surf, has_call,
            "generic error must satisfy surfaceId XOR functionCallId: {v}"
        );
    }
}

fn display_text(rt: &DynamicRuntime, session: &SessionId, surface: &str, key: &str) -> String {
    let cid = rt
        .node_component_id(session, surface, &NodeKey::from(key))
        .unwrap();
    rt.surface_host(session, surface)
        .unwrap()
        .get(cid)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .text()
        .to_owned()
}

// ---------------------------------------------------------------------------
// 1. Full 6 inbound / 4 outbound roundtrip + dataModel-first + null-delete + generation isolation
// ---------------------------------------------------------------------------
#[test]
fn full_v1_envelope_roundtrip_and_session_generation_isolation() {
    let (mut adapter, mut rt, _) = setup_adapter_and_runtime(A2uiConfig {
        timestamp_override: Some("2026-12-23T10:00:00Z".to_owned()),
        ..A2uiConfig::default()
    });
    let s1 = SessionId::from("sess_a");
    let s2 = SessionId::from("sess_b");

    // Single-message createSurface applies dataModel BEFORE evaluating components.
    let create = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "main",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "sendDataModel": true,
            "metadata": {
                "extensions": {
                    "org_tekes_tag": "demo"
                }
            },
            "dataModel": {
                "secret": "top-secret",
                "title": "Hello A2UI",
                "note": "keep-me"
            },
            "components": [
                {
                    "id": "root",
                    "component": "Card",
                    "child": "col"
                },
                {
                    "id": "col",
                    "component": "Column",
                    "children": ["heading", "remote_lbl", "go_btn"]
                },
                {
                    "id": "heading",
                    "component": "Text",
                    "text": { "@path": "/title" },
                    "@metadata": { "extensions": { "org_tekes_note": "v1" } }
                },
                {
                    "id": "remote_lbl",
                    "component": "Text",
                    "text": { "@call": "remoteLookup", "args": { "k": "alpha" } }
                },
                {
                    "id": "go_btn",
                    "@catalogId": CUSTOM_CATALOG_ID,
                    "component": "CustomAction",
                    "label": "Run",
                    "action": {
                        "event": {
                            "name": "submitOrder",
                            "userMessage": { "@path": "/title" },
                            "context": { "note": { "@path": "/note" } }
                        }
                    }
                }
            ]
        }
    });

    let emitted = adapter.process_json(&mut rt, &s1, &create.to_string());
    assert_eq!(display_text(&rt, &s1, "main", "heading"), "Hello A2UI");
    assert_eq!(
        adapter
            .surface_extensions("main")
            .unwrap()
            .get("org_tekes_tag"),
        Some(&json!("demo"))
    );

    // Outbound callAgentFunction must carry resolved catalogId and non-@ @call name.
    assert_eq!(emitted.len(), 1);
    let rpc_out: Value = serde_json::from_str(&emitted[0]).unwrap();
    assert_eq!(rpc_out["version"], "1.0");
    assert_eq!(rpc_out["callAgentFunction"]["surfaceId"], "main");
    assert_eq!(
        rpc_out["callAgentFunction"]["callFunction"]["@call"],
        "remoteLookup"
    );
    assert_eq!(
        rpc_out["callAgentFunction"]["callFunction"]["catalogId"],
        BASIC_CORE_V1_CATALOG_ID
    );
    assert_eq!(
        rpc_out["callAgentFunction"]["callFunction"]["args"]["limit"],
        5.0
    );
    let call_id = rpc_out["callAgentFunction"]["functionCallId"]
        .as_str()
        .unwrap()
        .to_owned();

    // agentFunctionResponse updates the live Text node.
    let resp = json!({
        "version": "1.0",
        "agentFunctionResponse": {
            "functionCallId": call_id,
            "value": "Resolved Alpha"
        }
    });
    assert!(
        adapter
            .process_json(&mut rt, &s1, &resp.to_string())
            .is_empty()
    );
    assert_eq!(
        display_text(&rt, &s1, "main", "remote_lbl"),
        "Resolved Alpha"
    );

    // updateDataModel: explicit null translates to DataOp::Delete.
    let del_note = json!({
        "version": "1.0",
        "updateDataModel": {
            "surfaceId": "main",
            "path": "/note",
            "value": null
        }
    });
    adapter.process_json(&mut rt, &s1, &del_note.to_string());
    assert_eq!(
        rt.surface_data(&s1, "main")
            .unwrap()
            .get(&AbsolutePath::parse("/note").unwrap()),
        None
    );

    // updateComponents replaces full component definition (omitting @metadata clears old).
    let upd_comp = json!({
        "version": "1.0",
        "updateComponents": {
            "surfaceId": "main",
            "components": [
                {
                    "id": "heading",
                    "component": "Text",
                    "text": "Updated"
                }
            ]
        }
    });
    adapter.process_json(&mut rt, &s1, &upd_comp.to_string());
    assert_eq!(display_text(&rt, &s1, "main", "heading"), "Updated");

    let first = rt.surface_instance(&s1, "main").unwrap().clone();
    adapter
        .set_action_extensions(
            &first,
            BTreeMap::from([("org_tekes_source".into(), json!("host"))]),
        )
        .unwrap();
    assert!(
        adapter
            .set_action_extensions(&first, BTreeMap::from([("bad-key".into(), json!(1))]))
            .is_err()
    );
    // Click cross-catalog button -> action envelope includes catalogId, userMessage, timestamp.
    let btn_id = rt
        .node_component_id(&s1, "main", &NodeKey::from("go_btn"))
        .unwrap();
    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 320.0, 200.0);
    rt.render_surface(
        &s1,
        "main",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    rt.surface_host_mut(&s1, "main")
        .unwrap()
        .focus(Some(btn_id), true);
    let action_frames = adapter.dispatch_event_json(
        &mut rt,
        &s1,
        "main",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        },
    );
    assert_eq!(action_frames.len(), 1);
    let action_json: Value = serde_json::from_str(&action_frames[0]).unwrap();
    assert_eq!(action_json["version"], "1.0");
    assert_eq!(action_json["action"]["name"], "submitOrder");
    assert_eq!(
        action_json["action"]["metadata"],
        json!({"extensions":{"org_tekes_source":"host"}})
    );
    assert_eq!(action_json["action"]["userMessage"], "Hello A2UI");
    assert_eq!(action_json["action"]["catalogId"], CUSTOM_CATALOG_ID);
    assert_eq!(action_json["action"]["timestamp"], "2026-12-23T10:00:00Z");

    // a2uiRendererDataModel is scoped strictly to s1 (never leaks to s2).
    let dm_s1 = adapter.renderer_data_model_json(&rt, &s1);
    let dm_s2 = adapter.renderer_data_model_json(&rt, &s2);
    assert_eq!(dm_s1["version"], "1.0");
    assert!(dm_s1["surfaces"]["main"].is_object());
    assert!(dm_s2["surfaces"].as_object().unwrap().is_empty());

    // callRendererFunction without surfaceId uses empty {} context (cannot read s1 secret).
    let call_no_surf = json!({
        "version": "1.0",
        "callRendererFunction": {
            "functionCallId": "rf_1",
            "callFunction": {
                "@call": "ping",
                "catalogId": BASIC_CORE_V1_CATALOG_ID
            }
        }
    });
    let r1: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s1, &call_no_surf.to_string())[0])
            .unwrap();
    assert_eq!(r1["rendererFunctionResponse"]["functionCallId"], "rf_1");
    assert_eq!(r1["rendererFunctionResponse"]["value"], Value::Null);

    // callRendererFunction for void function returns "value": null.
    let call_void = json!({
        "version": "1.0",
        "callRendererFunction": {
            "surfaceId": "main",
            "functionCallId": "rf_void",
            "callFunction": {
                "@call": "notify",
                "catalogId": BASIC_CORE_V1_CATALOG_ID
            }
        }
    });
    let rv: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s1, &call_void.to_string())[0])
            .unwrap();
    assert_eq!(rv["rendererFunctionResponse"]["functionCallId"], "rf_void");
    assert_eq!(rv["rendererFunctionResponse"]["value"], Value::Null);

    // deleteSurface is idempotent; recreating same surfaceId advances generation and drops stale RPC.
    let del = json!({ "version": "1.0", "deleteSurface": { "surfaceId": "main" } });
    assert!(
        adapter
            .process_json(&mut rt, &s1, &del.to_string())
            .is_empty()
    );
    assert!(
        adapter
            .process_json(&mut rt, &s1, &del.to_string())
            .is_empty()
    );
    let old_gen = 1u64;
    let create_again = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "main",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                { "id": "root", "component": "Text", "text": { "@call": "remoteLookup", "args": { "k": "beta" } } }
            ]
        }
    });
    let emitted2 = adapter.process_json(&mut rt, &s1, &create_again.to_string());
    let new_gen = rt.surface_instance(&s1, "main").unwrap().generation.0;
    assert!(new_gen > old_gen);
    assert!(
        adapter
            .set_action_extensions(&first, BTreeMap::new())
            .is_err()
    );
    let stale = json!({
        "version": "1.0",
        "agentFunctionResponse": {
            "functionCallId": call_id,
            "value": "STALE"
        }
    });
    assert!(
        adapter
            .process_json(&mut rt, &s1, &stale.to_string())
            .is_empty()
    );
    let _ = emitted2;
    assert_eq!(display_text(&rt, &s1, "main", "root"), "");
}

#[test]
fn pending_rpc_cannot_cross_recreated_surface_or_consume_its_new_call() {
    let (mut adapter, mut rt, _) = setup_adapter_and_runtime(A2uiConfig::default());
    let session = SessionId::from("generation");
    let create = json!({"version":"1.0","createSurface":{
        "surfaceId":"same","catalogId":BASIC_CORE_V1_CATALOG_ID,
        "components":[{"id":"root","component":"Text","text":{
            "@call":"remoteLookup","args":{"k":"same"}
        }}]
    }})
    .to_string();
    let start = |adapter: &mut A2uiAdapter, rt: &mut DynamicRuntime| {
        let frames = adapter.process_json(rt, &session, &create);
        assert_eq!(frames.len(), 1);
        let frame: Value = serde_json::from_str(&frames[0]).unwrap();
        let id = frame["callAgentFunction"]["functionCallId"]
            .as_str()
            .unwrap()
            .to_owned();
        let generation = rt.surface_instance(&session, "same").unwrap().generation;
        (generation, id)
    };
    let (old_generation, old_id) = start(&mut adapter, &mut rt);
    // Delete before the first response. The new instance requests identical arguments.
    let delete = json!({"version":"1.0","deleteSurface":{"surfaceId":"same"}});
    assert!(
        adapter
            .process_json(&mut rt, &session, &delete.to_string())
            .is_empty()
    );
    let (new_generation, new_id) = start(&mut adapter, &mut rt);
    assert!(new_generation.0 > old_generation.0);
    assert_ne!(old_id, new_id);
    for (id, value, expected) in [(old_id, "stale", ""), (new_id, "current", "current")] {
        let response = json!({"version":"1.0","agentFunctionResponse":{
            "functionCallId":id,"value":value
        }});
        assert!(
            adapter
                .process_json(&mut rt, &session, &response.to_string())
                .is_empty()
        );
        assert_eq!(display_text(&rt, &session, "same", "root"), expected);
    }
}

#[test]
fn media_data_urls_require_a_nonempty_subtype_before_parameters() {
    for kind in ["image", "audio", "video"] {
        for suffix in [",payload", ";base64,cGF5bG9hZA==", "/png,payload"] {
            let url = format!("data:{kind}/{suffix}");
            let diag = validate_media_url(&url).unwrap_err();
            assert_eq!(diag.code, "URL_BLOCKED");
            assert_eq!(diag.redacted_scheme, "data:");
        }
    }
    for url in [
        "data:IMAGE/PNG;base64,AAAA",
        "data:audio/ogg,bytes",
        "data:video/mp4;base64,AAAA",
    ] {
        validate_media_url(url).unwrap();
    }
    assert!(validate_media_url("data:IMAGE/SVG+XML;charset=utf-8,bytes").is_err());
}

// ---------------------------------------------------------------------------
// 2. Honest partial-capability negotiation
// ---------------------------------------------------------------------------
#[test]
fn partial_capability_negotiation_never_advertises_official_basic_id() {
    let config = A2uiConfig::default();
    let inline = vec![basic_core_v1_catalog_definition()];

    // When agent does not accept inline catalogs, inlineCatalogs is omitted.
    let caps_no_inline = build_renderer_capabilities(
        &config,
        &[
            OFFICIAL_BASIC_CATALOG_ID.to_owned(),
            BASIC_CORE_V1_CATALOG_ID.to_owned(),
        ],
        &inline,
        Some(&AgentCapabilities {
            v1_0: AgentCapabilitiesV1 {
                supported_catalog_ids: vec![BASIC_CORE_V1_CATALOG_ID.to_owned()],
                accepts_inline_catalogs: false,
            },
        }),
    )
    .unwrap();
    assert!(
        !caps_no_inline
            .v1_0
            .supported_catalog_ids
            .contains(&OFFICIAL_BASIC_CATALOG_ID.to_owned())
    );
    assert_eq!(
        caps_no_inline.v1_0.supported_catalog_ids,
        vec![BASIC_CORE_V1_CATALOG_ID.to_owned()]
    );
    assert!(caps_no_inline.v1_0.inline_catalogs.is_none());

    // When agent accepts inline catalogs, validated subset schema is attached.
    let caps_with_inline = build_renderer_capabilities(
        &config,
        &[BASIC_CORE_V1_CATALOG_ID.to_owned()],
        &inline,
        Some(&AgentCapabilities {
            v1_0: AgentCapabilitiesV1 {
                supported_catalog_ids: vec![],
                accepts_inline_catalogs: true,
            },
        }),
    )
    .unwrap();
    assert!(caps_with_inline.v1_0.inline_catalogs.is_some());
}

// ---------------------------------------------------------------------------
// 3. All 14 official error codes + XOR constraint + Strict vs Relaxed mode
// ---------------------------------------------------------------------------
#[test]
fn all_14_official_error_codes_and_strict_vs_relaxed_theme() {
    for code in A2uiErrorCode::ALL {
        let err = if code.is_validation_code() {
            A2uiError::validation(code, "s1", "/components/0/text", "bad field")
        } else if matches!(
            code,
            A2uiErrorCode::InvalidFunctionCall | A2uiErrorCode::UnknownFunction
        ) {
            A2uiError::generic_call(code, "call_99", "bad call")
        } else {
            A2uiError::generic_surface(code, "s1", "bad state")
        };
        assert_valid_error_envelope(&err.to_outbound_json(), code);
    }

    // Also verify concrete protocol triggers for key codes.
    let (mut adapter, mut rt, _) = setup_adapter_and_runtime(A2uiConfig::default());
    let s = SessionId::from("s_err");

    // INTEGRITY_ERROR: duplicate active surfaceId.
    let create = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "dup",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [{ "id": "root", "component": "Text", "text": "ok" }]
        }
    });
    adapter.process_json(&mut rt, &s, &create.to_string());
    let dup_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &create.to_string())[0]).unwrap();
    assert_valid_error_envelope(&dup_err, A2uiErrorCode::IntegrityError);

    // CATALOG_NOT_FOUND: unregistered catalogId (no fallback to supportedCatalogIds).
    let no_cat = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "nocat",
            "components": [{ "id": "root", "component": "Text", "text": "x" }]
        }
    });
    let cat_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &no_cat.to_string())[0]).unwrap();
    assert_valid_error_envelope(&cat_err, A2uiErrorCode::CatalogNotFound);

    // UNALLOWED_PARENT: Card under Button.
    let bad_parent = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "up",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                { "id": "root", "component": "Button", "child": "c", "action": { "event": { "name": "tap" } } },
                { "id": "c", "component": "Card", "child": "t" },
                { "id": "t", "component": "Text", "text": "hi" }
            ]
        }
    });
    let up_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bad_parent.to_string())[0])
            .unwrap();
    assert_valid_error_envelope(&up_err, A2uiErrorCode::UnallowedParent);

    // UNALLOWED_CHILD: Button inside Card (Card only allows Column, Text).
    let bad_child = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "uc",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                { "id": "root", "component": "Card", "child": "b" },
                { "id": "b", "component": "Button", "child": "t", "action": { "event": { "name": "tap" } } },
                { "id": "t", "component": "Text", "text": "no" }
            ]
        }
    });
    let uc_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bad_child.to_string())[0])
            .unwrap();
    assert_valid_error_envelope(&uc_err, A2uiErrorCode::UnallowedChild);

    // INVALID_RESERVED_KEY: unknown single-@ key.
    let bad_at = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "rk",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                { "id": "root", "component": "Text", "text": "hi", "@unknown": true }
            ]
        }
    });
    let rk_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bad_at.to_string())[0]).unwrap();
    assert_valid_error_envelope(&rk_err, A2uiErrorCode::InvalidReservedKey);

    // INVALID_ACTION: action missing both event and functionCall.
    let bad_act = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "act",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                { "id": "root", "component": "Button", "child": "lbl", "action": {} },
                { "id": "lbl", "component": "Text", "text": "x" }
            ]
        }
    });
    let act_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bad_act.to_string())[0]).unwrap();
    assert_valid_error_envelope(&act_err, A2uiErrorCode::InvalidAction);

    // DATA_ERROR: invalid RFC 6901 escape.
    let bad_data = json!({
        "version": "1.0",
        "updateDataModel": {
            "surfaceId": "dup",
            "path": "/bad~2esc",
            "value": "x"
        }
    });
    let data_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bad_data.to_string())[0]).unwrap();
    assert_valid_error_envelope(&data_err, A2uiErrorCode::DataError);

    // Strict rejects createSurface.theme; Relaxed drops it with warning and never applies it.
    let with_theme = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "th",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "theme": { "primaryColor": "#ff0000" },
            "components": [{ "id": "root", "component": "Text", "text": "themed?" }]
        }
    });
    let strict_res: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &with_theme.to_string())[0])
            .unwrap();
    assert_valid_error_envelope(&strict_res, A2uiErrorCode::ValidationFailed);

    let (mut relaxed, mut rt_rel, _) = setup_adapter_and_runtime(A2uiConfig {
        validation_mode: A2uiValidationMode::Relaxed,
        ..A2uiConfig::default()
    });
    let rel_out = relaxed.process_json(&mut rt_rel, &s, &with_theme.to_string());
    assert!(rel_out.is_empty());
    assert!(
        relaxed
            .diagnostics()
            .iter()
            .any(|d| d.code == "RELAXED_IGNORED" && d.message.contains("theme"))
    );

    // Sanity check enum helper.
    assert!(matches!(
        A2uiErrorPayload::Generic {
            code: A2uiErrorCode::CatalogError,
            target: ErrorTarget::Surface("s".into()),
            message: "m".into(),
        }
        .to_outbound_json()["error"]["code"]
            .as_str(),
        Some("CATALOG_ERROR")
    ));
}

// ---------------------------------------------------------------------------
// 4. Security boundaries: UAX #31, Surface reserved, @@ escape, $ref, regex ReDoS, URLs, legacy rejection
// ---------------------------------------------------------------------------
#[test]
fn security_identifiers_refs_redos_urls_and_legacy_rejection() {
    // UAX #31 & reserved names & @@ escaping.
    assert!(is_valid_uax31("valid_Id1"));
    assert!(!is_valid_uax31("1bad"));
    assert!(!is_valid_uax31("bad-id"));
    assert!(!is_valid_uax31("has space"));
    assert_eq!(
        validate_component_name("Surface", "s", "/components/0")
            .unwrap_err()
            .code(),
        A2uiErrorCode::ValidationFailed
    );
    assert!(validate_extension_key("a2ui_official", "s", "/m").unwrap());
    assert!(!validate_extension_key("org_tekes_ext", "s", "/m").unwrap());
    assert!(is_single_at_reserved_key("@"));
    assert!(is_single_at_reserved_key("@foo"));
    assert!(!is_single_at_reserved_key("@@foo"));
    let escaped = unescape_literal_object(
        &json!({ "@@path": "/ok", "nested": { "@@x": 1 } }),
        "s",
        "/",
        0,
        10,
    )
    .unwrap();
    assert_eq!(escaped["@path"], "/ok");
    assert_eq!(escaped["nested"]["@x"], 1);

    // External $ref lockdown & requiresUserActivation + allowedCallers check.
    let bad_ref = json!({
        "protocolVersion": "1.0",
        "catalogId": "https://example.com/bad",
        "components": {
            "X": { "$ref": "https://evil.example/schema.json#/$defs/Foo" }
        }
    });
    assert_eq!(
        validate_catalog_definition(&bad_ref).unwrap_err().code(),
        A2uiErrorCode::CatalogError
    );
    let bad_policy = json!({
        "protocolVersion": "1.0",
        "catalogId": "https://example.com/bad2",
        "functions": {
            "danger": {
                "type": "object",
                "properties": { "@call": { "const": "danger" } },
                "required": ["@call"],
                "returnType": "void",
                "allowedCallers": "rendererOrAgent",
                "requiresUserActivation": true
            }
        }
    });
    assert_eq!(
        validate_catalog_definition(&bad_policy).unwrap_err().code(),
        A2uiErrorCode::CatalogError
    );

    // Omitted protocolVersion defaults to "0.9" and is rejected.
    let v09_cat = json!({
        "catalogId": "https://example.com/old",
        "components": {}
    });
    assert_eq!(
        validate_catalog_definition(&v09_cat).unwrap_err().code(),
        A2uiErrorCode::CatalogError
    );

    // A2UI regex dialect & 4 static ReDoS guards & >4096 input cap.
    assert!(
        CompiledA2uiRegex::compile("^[a-z]+$", "s")
            .unwrap()
            .is_match("hello")
            .unwrap()
    );
    assert!(
        !CompiledA2uiRegex::compile("^a.b$", "s")
            .unwrap()
            .is_match("a\nb")
            .unwrap()
    );
    assert!(
        !CompiledA2uiRegex::compile("abc", "s")
            .unwrap()
            .is_match(&"a".repeat(MAX_REGEX_INPUT_CODE_POINTS + 1))
            .unwrap()
    );
    for bad_pat in [
        "a".repeat(257),
        "(a+)+$".to_owned(),
        "(a|a)+$".to_owned(),
        "a+a+$".to_owned(),
        "(a)\\1".to_owned(),
        "(?<=a)b".to_owned(),
        "(?<name>a)".to_owned(),
        "\\p{Letter}".to_owned(),
        "(?i)abc".to_owned(),
    ] {
        assert_eq!(
            CompiledA2uiRegex::compile(&bad_pat, "s")
                .unwrap_err()
                .code(),
            A2uiErrorCode::ExpressionError,
            "pattern should be rejected: {bad_pat}"
        );
    }

    // URL policy: Block, Never Clean Up + redacted diagnostics.
    assert!(validate_media_url("https://cdn.example.com/a.png").is_ok());
    assert!(validate_media_url("/images/logo.png").is_ok());
    assert!(validate_media_url("data:image/png;base64,AAAA").is_ok());
    for bad_media in [
        " https://example.com/a.png",
        "https://user:pass@example.com/a.png",
        "https://example.com/a\\b.png",
        "data:image/svg+xml;base64,PHN2Zz4=",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "//evil.example/a.png",
    ] {
        let diag = validate_media_url(bad_media).unwrap_err();
        assert_eq!(diag.code, "URL_BLOCKED");
        assert!(!diag.redacted_scheme.contains("pass"));
    }
    assert!(validate_navigation_url("https://a2ui.org/spec").is_ok());
    assert!(validate_navigation_url("mailto:hi@example.com").is_ok());
    assert!(validate_navigation_url("tel:+123456").is_ok());
    for bad_nav in [
        "/relative/path",
        "//evil.example",
        "javascript:alert(1)",
        "file:///tmp/x",
        "data:text/html,<h1>x</h1>",
    ] {
        assert_eq!(
            validate_navigation_url(bad_nav).unwrap_err().code,
            "URL_BLOCKED"
        );
    }

    // Runtime permission checks: callRendererFunction on rendererOnly & agentOnly bound in UI.
    let (mut adapter, mut rt, blocked) = setup_adapter_and_runtime(A2uiConfig::default());
    let s = SessionId::from("s_sec");
    let call_ro = json!({
        "version": "1.0",
        "callRendererFunction": {
            "functionCallId": "ro_1",
            "callFunction": {
                "@call": "required",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "args": { "value": "x" }
            }
        }
    });
    let ro_resp: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &call_ro.to_string())[0]).unwrap();
    assert_eq!(
        ro_resp["rendererFunctionResponse"]["error"]["code"],
        "INVALID_FUNCTION_CALL"
    );

    let bind_agent_only = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "ao",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                {
                    "id": "root",
                    "component": "Text",
                    "text": { "@call": "agentSecret" }
                }
            ]
        }
    });
    let ao_err: Value =
        serde_json::from_str(&adapter.process_json(&mut rt, &s, &bind_agent_only.to_string())[0])
            .unwrap();
    assert_valid_error_envelope(&ao_err, A2uiErrorCode::ValidationFailed);

    for template in [
        "${agentSecret()}",
        "${formatNumber(value: agentSecret())}",
        "${openUrl(url: 'https://example.org')}",
    ] {
        let mut nested = bind_agent_only.clone();
        nested["createSurface"]["components"][0]["text"] =
            json!({"@call":"formatString","args":{"value":template}});
        let out = adapter.process_json(&mut rt, &s, &nested.to_string());
        assert_valid_error_envelope(
            &serde_json::from_str(&out[0]).unwrap(),
            A2uiErrorCode::ExpressionError,
        );
    }
    // Media URL blocked inside Image component records redacted diagnostic.
    let bad_img = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "img",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [
                {
                    "id": "root",
                    "component": "Image",
                    "url": "javascript:alert(1)"
                }
            ]
        }
    });
    adapter.process_json(&mut rt, &s, &bad_img.to_string());
    assert_eq!(display_text(&rt, &s, "img", "root"), "");
    assert_eq!(adapter.blocked_urls().len(), 1);
    assert_eq!(blocked.lock().unwrap().len(), 0);

    // Mutate a valid v1.0 request at the validation boundary. Test both
    // standalone invalid envelopes and mixed messages that Relaxed might drop.
    for mode in [A2uiValidationMode::Strict, A2uiValidationMode::Relaxed] {
        let (mut adapter, mut rt, _) = setup_adapter_and_runtime(A2uiConfig {
            validation_mode: mode,
            ..Default::default()
        });
        let valid = json!({"version":"1.0","createSurface":{
            "surfaceId":"x","catalogId":BASIC_CORE_V1_CATALOG_ID,
            "components":[{"id":"root","component":"Text","text":"a"}]
        }});
        let mut reject = |input: &Value, path: &str| {
            let frames = adapter.process_json(&mut rt, &s, &input.to_string());
            assert_eq!(frames.len(), 1, "{mode:?} at {path}");
            let out: Value = serde_json::from_str(&frames[0]).unwrap();
            assert_valid_error_envelope(&out, A2uiErrorCode::ValidationFailed);
            assert_eq!(out["error"]["path"], path);
            assert!(rt.surface_instance(&s, "x").is_none());
        };
        for (key, value) in [
            ("beginRendering", json!({"surfaceId":"x","root":"r"})),
            ("surfaceUpdate", json!({"surfaceId":"x","components":[]})),
            ("server_to_client", json!({})),
            ("dataModelUpdate", json!({})),
        ] {
            for mut input in [json!({"version":"1.0"}), valid.clone()] {
                input[key] = value.clone();
                reject(&input, &format!("/{key}"));
            }
        }
        for (key, value) in [
            ("usageHint", json!("h1")),
            ("checks", json!([])),
            ("accessibility", json!({})),
            ("catalogId", json!(BASIC_CORE_V1_CATALOG_ID)),
            ("metadata", json!({})),
        ] {
            let mut input = valid.clone();
            input["createSurface"]["components"][0][key] = value;
            reject(&input, &format!("/createSurface/components/0/{key}"));
        }
        for version in ["v0.9", "0.9", "0.8"] {
            let mut input = valid.clone();
            input["version"] = json!(version);
            reject(&input, "/version");
        }
        for binding in [json!({"path":"/title"}), json!({"call":"formatString"})] {
            let mut input = valid.clone();
            input["createSurface"]["components"][0]["text"] = binding;
            reject(&input, "/createSurface/components/0/text");
        }
        let mut future = valid;
        future["futureEnvelopeField"] = json!(true);
        future["createSurface"]["components"][0]["futureProperty"] = json!("ignored");
        if mode == A2uiValidationMode::Strict {
            reject(&future, "/futureEnvelopeField");
        } else {
            assert!(
                adapter
                    .process_json(&mut rt, &s, &future.to_string())
                    .is_empty()
            );
            assert_eq!(display_text(&rt, &s, "x", "root"), "a");
            for field in ["futureEnvelopeField", "futureProperty"] {
                assert!(
                    adapter
                        .diagnostics()
                        .iter()
                        .any(|d| d.code == "RELAXED_IGNORED" && d.message.contains(field))
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 5. All Basic Catalog v1.0 functions, formatString, CheckRule coercion
// ---------------------------------------------------------------------------
#[test]
fn basic_functions_format_string_and_check_rule_coercion() {
    let blocked = Arc::new(Mutex::new(Vec::new()));
    let opener: Arc<Mutex<Box<dyn UrlOpenerPolicy + Send>>> =
        Arc::new(Mutex::new(Box::new(RecordingUrlPolicy {
            opened: Vec::new(),
            allow: true,
        })));
    let mut cat = LocalCatalog::new(BASIC_CORE_V1_CATALOG_ID, "1.0");
    register_basic_v1_functions(&mut cat, opener, blocked, "en-US").unwrap();

    let mut data = DataStore::new();
    data.apply_ops(
        &[
            tekes_ui_dynamic::DataOp::Set {
                path: "/name".to_owned(),
                value: "Tekes".into(),
            },
            tekes_ui_dynamic::DataOp::Set {
                path: "/count".to_owned(),
                value: 0.0.into(),
            },
            tekes_ui_dynamic::DataOp::Set {
                path: "/dt".to_owned(),
                value: "2026-01-16T14:30:05Z".into(),
            },
        ],
        &ResourceQuota::default(),
    )
    .unwrap();
    let surf = SurfaceInstanceKey {
        session_id: "s".into(),
        surface_id: "f".into(),
        generation: SurfaceGeneration(1),
    };
    let scope = EvalScope::Collection {
        base_path: AbsolutePath::parse("/").unwrap(),
        item_index: 2,
    };
    let ctx = FunctionEvalContext {
        surface: Some(&surf),
        scope: &scope,
        user_activated: false,
        data: &data,
    };

    // formatString: \${ escape, @index(offset: 1), nested calls, pluralize empty string.
    let rendered = evaluate_format_string(
        "\\${raw} #${@index(offset: 1)} ${/name} ${formatDate(value: /dt, format: 'MMM dd, yyyy HH:mm')} [${pluralize(value: /count, zero: '', other: 'items')}] ${formatCurrency(value: 1234.5, currency: 'USD')}",
        &ctx,
        &CatalogId::from(BASIC_CORE_V1_CATALOG_ID),
        "en-US",
        0,
        100,
    )
    .unwrap();
    assert_eq!(rendered, "${raw} #3 Tekes Jan 16, 2026 14:30 [] $1,234.50");

    for template in [
        "${formatNumber(value: 1, decimals: 65536)}",
        "${formatCurrency(value: 1, currency: 'USD', decimals: 1e100)}",
        "${and(__len: 1e100)}",
        "${@index(offset: 'invalid')}",
        "${formatNumber(value: 1, value: 2)}",
    ] {
        assert!(
            evaluate_format_string(
                template,
                &ctx,
                &CatalogId::from(BASIC_CORE_V1_CATALOG_ID),
                "en-US",
                0,
                100
            )
            .is_err(),
            "{template}"
        );
    }
    // Logical functions & DynamicBoolean coercion.
    assert!(coerce_dynamic_boolean(&DynamicValue::String("TRUE".into())));
    assert!(!coerce_dynamic_boolean(&DynamicValue::String(
        "false".into()
    )));
    let vr_false = DynamicValue::Object(BTreeMap::from([(
        "valid".to_owned(),
        DynamicValue::Bool(false),
    )]));
    assert!(!coerce_dynamic_boolean(&vr_false));

    // and requires minItems: 2.
    let mut one_arg = BTreeMap::new();
    one_arg.insert(
        "values".to_owned(),
        DynamicValue::Array(vec![DynamicValue::Bool(true)]),
    );
    assert!(cat.function("and").unwrap().call(&ctx, &one_arg).is_err());

    // CheckRule 3 coercion & message priority rules.
    let fn_override = coerce_check_result(
        &DynamicValue::Object(BTreeMap::from([
            ("valid".to_owned(), DynamicValue::Bool(false)),
            ("message".to_owned(), DynamicValue::String("inner".into())),
        ])),
        true,
        Some("outer"),
    );
    assert_eq!(
        fn_override.as_object().unwrap().get("message"),
        Some(&DynamicValue::String("outer".into()))
    );
    let path_priority = coerce_check_result(
        &DynamicValue::Object(BTreeMap::from([
            ("valid".to_owned(), DynamicValue::Bool(false)),
            ("message".to_owned(), DynamicValue::String("inner".into())),
        ])),
        false,
        Some("fallback"),
    );
    assert_eq!(
        path_priority.as_object().unwrap().get("message"),
        Some(&DynamicValue::String("inner".into()))
    );
    let bool_coerced = coerce_check_result(&DynamicValue::Bool(false), false, Some("needed"));
    assert_eq!(
        bool_coerced.as_object().unwrap().get("severity"),
        Some(&DynamicValue::String("error".into()))
    );
    assert_eq!(
        bool_coerced.as_object().unwrap().get("message"),
        Some(&DynamicValue::String("needed".into()))
    );

    // openUrl requires user activation.
    let mut open_args = BTreeMap::new();
    open_args.insert(
        "url".to_owned(),
        DynamicValue::String("https://a2ui.org".into()),
    );
    assert_eq!(
        cat.function("openUrl")
            .unwrap()
            .call(&ctx, &open_args)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::UserActivationRequired
    );
    let activated_ctx = FunctionEvalContext {
        user_activated: true,
        ..ctx
    };
    assert_eq!(
        cat.function("openUrl")
            .unwrap()
            .call(&activated_ctx, &open_args)
            .unwrap(),
        DynamicValue::Null
    );

    // Verify all 14 Basic functions are registered.
    for name in [
        "required",
        "regex",
        "length",
        "numeric",
        "email",
        "formatString",
        "formatNumber",
        "formatCurrency",
        "formatDate",
        "pluralize",
        "and",
        "or",
        "not",
        "openUrl",
    ] {
        assert!(
            cat.function(name).is_some(),
            "missing Basic function '{name}'"
        );
    }

    // Ensure full-target catalog fixture stays distinct from subset catalog ID.
    assert_ne!(OFFICIAL_BASIC_CATALOG_ID, BASIC_CORE_V1_CATALOG_ID);

    // Strict ISO 8601 date/time rejections (no silent zeroing or invalid leap days).
    for bad_date in [
        "2025-02-29",
        "2026-04-31",
        "2026-01-16T24:00:00Z",
        "2026-01-16T12:60:00Z",
        "2026-01-16T12:00:00+99:00",
        "2026-01-16Tbad",
        "2026-1-6",
    ] {
        let res = evaluate_format_string(
            &format!("${{formatDate(value: '{bad_date}', format: 'yyyy-MM-dd')}}"),
            &ctx,
            &CatalogId::from(BASIC_CORE_V1_CATALOG_ID),
            "en-US",
            0,
            100,
        );
        assert!(res.is_err(), "expected invalid date '{bad_date}' to error");
    }
}

// ---------------------------------------------------------------------------
// 6. Independent wire-acceptance regressions (#572 repair)
// ---------------------------------------------------------------------------
#[test]
fn independent_wire_regressions_session_isolation_streaming_and_strict_subset() {
    let setup = || {
        let mut a = A2uiAdapter::new(A2uiConfig::default());
        a.register_catalog_metadata(
            validate_catalog_definition(&basic_core_v1_catalog_definition()).unwrap(),
        )
        .unwrap();
        let mut c = LocalCatalog::new(BASIC_CORE_V1_CATALOG_ID, "1.0");
        c.register_component(TestCol);
        c.register_component(TestText);
        let mut r = LocalCatalogRegistry::new();
        r.register_catalog(c).unwrap();
        (a, DynamicRuntime::new(r, ResourceQuota::default()))
    };
    let create = |send: bool| {
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "same",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "sendDataModel": send,
                "dataModel": { "note": "local" }
            }
        })
    };

    // 1. Independent sessions sharing surfaceId must NEVER share sendDataModel permission.
    let (mut a, mut r) = setup();
    assert!(
        a.process_json(&mut r, &"first".into(), &create(true).to_string())
            .is_empty()
    );
    let second = a.process_json(&mut r, &"second".into(), &create(false).to_string());
    assert!(
        a.renderer_data_model_json(&r, &"second".into())["surfaces"]
            .get("same")
            .is_none(),
        "second output {second:?} published without consent"
    );
    assert!(
        a.renderer_data_model_json(&r, &"first".into())["surfaces"]
            .get("same")
            .is_some()
    );

    // 2. Failed creation (self-cycle) must NOT retain sendDataModel permission or dirty state.
    let (mut a, mut r) = setup();
    let mut bad = create(true);
    bad["createSurface"]["components"] =
        json!([{ "id": "root", "component": "Column", "children": ["root"] }]);
    let err = a.process_json(&mut r, &"user".into(), &bad.to_string());
    assert!(!err.is_empty());
    assert_valid_error_envelope(
        &serde_json::from_str(&err[0]).unwrap(),
        A2uiErrorCode::ValidationFailed,
    );
    let ok = a.process_json(&mut r, &"user".into(), &create(false).to_string());
    assert!(ok.is_empty(), "{ok:?}");
    assert!(
        a.renderer_data_model_json(&r, &"user".into())["surfaces"]
            .get("same")
            .is_none()
    );

    // 3. No registered catalog must advertise an empty supportedCatalogIds list (never fabricated).
    let caps = build_renderer_capabilities(&A2uiConfig::default(), &[], &[], None).unwrap();
    assert!(caps.v1_0.supported_catalog_ids.is_empty(), "{caps:?}");

    // 4. Streamed forward child reference buffers safely and preserves already-visible siblings.
    let (mut a, mut r) = setup();
    let session: SessionId = "user".into();
    assert!(
        a.process_json(&mut r, &session, &create(false).to_string())
            .is_empty()
    );
    let parent_msg = json!({
        "version": "1.0",
        "updateComponents": {
            "surfaceId": "same",
            "components": [
                { "id": "root", "component": "Column", "children": ["early", "late"] },
                { "id": "early", "component": "Text", "text": "visible" }
            ]
        }
    });
    assert!(
        a.process_json(&mut r, &session, &parent_msg.to_string())
            .is_empty()
    );
    let early_id = r
        .node_component_id(&session, "same", &"early".into())
        .unwrap();
    let early_mount = r
        .surface_host(&session, "same")
        .unwrap()
        .semantic_mount(early_id)
        .unwrap();
    let late_msg = json!({
        "version": "1.0",
        "updateComponents": {
            "surfaceId": "same",
            "components": [
                { "id": "late", "component": "Text", "text": "ok" }
            ]
        }
    });
    assert!(
        a.process_json(&mut r, &session, &late_msg.to_string())
            .is_empty()
    );
    assert_eq!(display_text(&r, &session, "same", "early"), "visible");
    assert_eq!(display_text(&r, &session, "same", "late"), "ok");
    assert_eq!(
        r.surface_host(&session, "same")
            .unwrap()
            .semantic_mount(early_id),
        Some(early_mount)
    );

    // 5. Strict validation rejects missing Text.text, wrong type Text.text = 23,
    //    and unimplemented variants (TextField obscured, ChoicePicker chips).
    for invalid_comp in [
        json!({ "id": "root", "component": "Text" }),
        json!({ "id": "root", "component": "Text", "text": 23 }),
        json!({ "id": "root", "component": "TextField", "label": "Pw", "value": "", "variant": "obscured" }),
        json!({ "id": "root", "component": "ChoicePicker", "options": [{ "label": "A", "value": "a" }], "value": [], "displayStyle": "chips" }),
    ] {
        let (mut a, mut r) = setup();
        let mut m = create(false);
        m["createSurface"]["components"] = json!([invalid_comp]);
        let out = a.process_json(&mut r, &"user".into(), &m.to_string());
        assert!(!out.is_empty(), "invalid accepted: {m}");
        assert_valid_error_envelope(
            &serde_json::from_str(&out[0]).unwrap(),
            A2uiErrorCode::ValidationFailed,
        );
    }

    // 6. Verify basic_core_v1_catalog_definition contains real schemas (no empty component/args stubs).
    let subset = basic_core_v1_catalog_definition();
    assert!(subset["$defs"]["anyComponent"]["oneOf"].is_array());
    assert!(subset["$defs"]["anyFunction"]["oneOf"].is_array());
    assert_eq!(subset["components"].as_object().unwrap().len(), 15);
    for (name, def) in subset["components"].as_object().unwrap() {
        assert!(
            def.get("properties").is_some() || def.get("allOf").is_some(),
            "component '{name}' has empty schema"
        );
    }
    for (name, def) in subset["functions"].as_object().unwrap() {
        let args = def["properties"]["args"].as_object().expect("args object");
        assert!(
            args.contains_key("properties") && args.contains_key("required"),
            "function '{name}' has unconstrained args"
        );
    }
}

fn expected_utc_date_prefix() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T")
}

#[test]
fn action_timestamp_defaults_to_real_utc_and_validates_override() {
    let trigger_action = |cfg: A2uiConfig| -> Value {
        let (mut adapter, mut rt, _) = setup_adapter_and_runtime(cfg);
        let s = SessionId::from("ts_sess");
        let create = json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "ts_surf",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "lbl", "component": "Text", "text": "Go" },
                    { "id": "root", "component": "Button", "child": "lbl", "action": { "event": { "name": "go" } } }
                ]
            }
        });
        assert!(
            adapter
                .process_json(&mut rt, &s, &create.to_string())
                .is_empty()
        );
        let mut text = CpuTextHost;
        let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
        rt.render_surface(
            &s,
            "ts_surf",
            &mut Scene::default(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
        let btn_id = rt
            .node_component_id(&s, "ts_surf", &NodeKey::from("root"))
            .unwrap();
        rt.surface_host_mut(&s, "ts_surf")
            .unwrap()
            .focus(Some(btn_id), true);
        let out = adapter.dispatch_event_json(
            &mut rt,
            &s,
            "ts_surf",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down: true,
            },
        );
        serde_json::from_str(&out[0]).unwrap()
    };

    // 1. Default uses current UTC RFC3339 (never hardcoded 2026-01-01T00:00:00Z).
    let live = trigger_action(A2uiConfig::default());
    let ts = live["action"]["timestamp"].as_str().expect("timestamp");
    let today_prefix = expected_utc_date_prefix();
    assert_ne!(ts, "2026-01-01T00:00:00Z");
    assert!(
        ts.starts_with(&today_prefix) && ts.ends_with('Z') && ts.len() == 20,
        "expected current UTC RFC3339 starting with {today_prefix}, got {ts}"
    );

    // 2. Explicit valid override is preserved verbatim.
    let overridden = trigger_action(A2uiConfig {
        timestamp_override: Some("2026-12-23T10:15:00Z".to_owned()),
        ..A2uiConfig::default()
    });
    assert_eq!(
        overridden["action"]["timestamp"],
        json!("2026-12-23T10:15:00Z")
    );

    // 3. Invalid override is rejected with VALIDATION_FAILED.
    let bad = trigger_action(A2uiConfig {
        timestamp_override: Some("not-a-timestamp".to_owned()),
        ..A2uiConfig::default()
    });
    assert_valid_error_envelope(&bad, A2uiErrorCode::ValidationFailed);
}

#[test]
fn all_14_official_error_codes_triggered_end_to_end_and_metadata_roundtrip() {
    use std::collections::BTreeSet;
    let mut triggered = BTreeSet::new();

    let (mut adapter, mut rt, _) = setup_adapter_and_runtime(A2uiConfig {
        max_expr_depth: 3,
        max_tree_depth: 3,
        ..A2uiConfig::default()
    });
    let s = SessionId::from("all14");

    let send_err = |a: &mut A2uiAdapter, r: &mut DynamicRuntime, msg: Value| -> Value {
        let out = a.process_json(r, &s, &msg.to_string());
        assert!(!out.is_empty(), "expected error for {msg}");
        serde_json::from_str(&out[0]).unwrap()
    };

    // 1. VALIDATION_FAILED: missing Text.text
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_val",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{ "id": "root", "component": "Text" }]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::ValidationFailed);
    triggered.insert(A2uiErrorCode::ValidationFailed);

    // 2. UNALLOWED_PARENT: Card under Button
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_up",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Button", "child": "c", "action": { "event": { "name": "tap" } } },
                    { "id": "c", "component": "Card", "child": "t" },
                    { "id": "t", "component": "Text", "text": "x" }
                ]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::UnallowedParent);
    triggered.insert(A2uiErrorCode::UnallowedParent);

    // 3. UNALLOWED_CHILD: Button inside Card
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_uc",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Card", "child": "b" },
                    { "id": "b", "component": "Button", "child": "t", "action": { "event": { "name": "tap" } } },
                    { "id": "t", "component": "Text", "text": "x" }
                ]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::UnallowedChild);
    triggered.insert(A2uiErrorCode::UnallowedChild);

    // 4. INTEGRITY_ERROR: duplicate active surfaceId (+ verify metadata.extensions / @metadata roundtrip)
    let ok_create = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "e_ok",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "metadata": { "extensions": { "a2ui_trace": true, "org_tekes_tag": "v1" } },
            "components": [{
                "id": "root",
                "component": "Text",
                "text": "ok",
                "@metadata": { "extensions": { "org_tekes_node": "meta1" } }
            }]
        }
    });
    let ok_out = adapter.process_json(&mut rt, &s, &ok_create.to_string());
    assert!(
        ok_out.is_empty(),
        "unexpected error on ok_create: {ok_out:?}"
    );
    let ext = adapter
        .surface_extensions_for_session(&s, "e_ok")
        .expect("surface extensions");
    assert_eq!(ext.get("org_tekes_tag"), Some(&json!("v1")));
    assert!(
        adapter
            .surface_extensions_for_session(&SessionId::from("other"), "e_ok")
            .is_none()
    );
    let e = send_err(&mut adapter, &mut rt, ok_create);
    assert_valid_error_envelope(&e, A2uiErrorCode::IntegrityError);
    triggered.insert(A2uiErrorCode::IntegrityError);

    // 5. CATALOG_NOT_FOUND: unregistered catalogId
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_cnf",
                "catalogId": "https://example.com/missing/catalog.json",
                "components": [{ "id": "root", "component": "Text", "text": "x" }]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::CatalogNotFound);
    triggered.insert(A2uiErrorCode::CatalogNotFound);

    // 6. CATALOG_ERROR: unregistered expression-level catalogId
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_ce",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{
                    "id": "root",
                    "component": "Text",
                    "text": { "@call": "foo", "catalogId": "https://example.com/missing/catalog.json" }
                }]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::CatalogError);
    triggered.insert(A2uiErrorCode::CatalogError);

    // 7. EXPRESSION_ERROR: openUrl bound in reactive UI expression (requiresUserActivation)
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_expr",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{
                    "id": "root",
                    "component": "Text",
                    "text": { "@call": "openUrl", "args": { "url": "https://a2ui.org" } }
                }]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::ExpressionError);
    triggered.insert(A2uiErrorCode::ExpressionError);

    // 8. EXECUTION_ERROR: callRendererFunction invoking @index in root scope
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "callRendererFunction": {
                "functionCallId": "c_exec",
                "callFunction": {
                    "@call": "@index",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID
                }
            }
        }),
    );
    assert_eq!(
        e["rendererFunctionResponse"]["error"]["code"],
        "EXECUTION_ERROR"
    );
    triggered.insert(A2uiErrorCode::ExecutionError);

    // 9. INVALID_FUNCTION_CALL: openUrl & missing required args on callRendererFunction
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "callRendererFunction": {
                "functionCallId": "c_inv_open",
                "callFunction": {
                    "@call": "openUrl",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "args": { "url": "https://a2ui.org" }
                }
            }
        }),
    );
    assert_eq!(
        e["rendererFunctionResponse"]["error"]["code"],
        "INVALID_FUNCTION_CALL"
    );
    let e_args = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "callRendererFunction": {
                "functionCallId": "c_inv_args",
                "callFunction": {
                    "@call": "formatNumber",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "args": {}
                }
            }
        }),
    );
    assert_eq!(
        e_args["rendererFunctionResponse"]["error"]["code"],
        "INVALID_FUNCTION_CALL"
    );
    triggered.insert(A2uiErrorCode::InvalidFunctionCall);

    // 10. UNKNOWN_FUNCTION: callRendererFunction calling unregistered function
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "callRendererFunction": {
                "functionCallId": "c_unk",
                "callFunction": {
                    "@call": "noSuchFn",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "args": {}
                }
            }
        }),
    );
    assert_eq!(
        e["rendererFunctionResponse"]["error"]["code"],
        "UNKNOWN_FUNCTION"
    );
    triggered.insert(A2uiErrorCode::UnknownFunction);

    // 11. RECURSION_LIMIT_EXCEEDED: deep component tree exceeding max_tree_depth=3
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_rec",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Column", "children": ["n1"] },
                    { "id": "n1", "component": "Column", "children": ["n2"] },
                    { "id": "n2", "component": "Column", "children": ["n3"] },
                    { "id": "n3", "component": "Column", "children": ["n4"] },
                    { "id": "n4", "component": "Text", "text": "too deep" }
                ]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::RecursionLimitExceeded);
    triggered.insert(A2uiErrorCode::RecursionLimitExceeded);

    // 12. DATA_ERROR: invalid RFC 6901 pointer escape
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "updateDataModel": {
                "surfaceId": "e_ok",
                "path": "/bad~2esc",
                "value": "x"
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::DataError);
    triggered.insert(A2uiErrorCode::DataError);

    // 13. INVALID_ACTION: action missing event and functionCall
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_act",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "lbl", "component": "Text", "text": "x" },
                    { "id": "root", "component": "Button", "child": "lbl", "action": {} }
                ]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::InvalidAction);
    triggered.insert(A2uiErrorCode::InvalidAction);

    // 14. INVALID_RESERVED_KEY: unknown single-@ key
    let e = send_err(
        &mut adapter,
        &mut rt,
        json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "e_rk",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{ "id": "root", "component": "Text", "text": "hi", "@unknown": true }]
            }
        }),
    );
    assert_valid_error_envelope(&e, A2uiErrorCode::InvalidReservedKey);
    triggered.insert(A2uiErrorCode::InvalidReservedKey);

    assert_eq!(triggered.len(), A2uiErrorCode::ALL.len());

    // Delete cleans up surface metadata extensions.
    assert!(
        adapter
            .process_json(
                &mut rt,
                &s,
                &json!({ "version": "1.0", "deleteSurface": { "surfaceId": "e_ok" } }).to_string(),
            )
            .is_empty()
    );
    assert!(adapter.surface_extensions_for_session(&s, "e_ok").is_none());

    // agentFunctionResponse error branch resolves cleanly without panic.
    let _ = adapter.process_json(
        &mut rt,
        &s,
        &json!({
            "version": "1.0",
            "agentFunctionResponse": {
                "functionCallId": "missing_rpc",
                "error": { "code": "UNKNOWN_FUNCTION", "message": "not found" }
            }
        })
        .to_string(),
    );
}

#[test]
fn logical_and_or_accept_dynamic_expression_arrays() {
    let mut asm = tekes_ui_a2ui::assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        tekes_ui_a2ui::BasicCatalogHostPorts::default(),
    )
    .expect("assemble");
    let s = SessionId::from("logic_sess");
    let create = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "logic_sf",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "dataModel": { "touched": false, "summary": "" },
            "components": [
                {
                    "id": "lbl_or",
                    "component": "Text",
                    "text": "OrCheck"
                },
                {
                    "id": "lbl_and",
                    "component": "Text",
                    "text": "AndCheck"
                },
                {
                    "id": "btn_or",
                    "component": "Button",
                    "child": "lbl_or",
                    "action": { "event": { "name": "okOr" } },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "or",
                                "args": {
                                    "values": [
                                        { "@call": "not", "args": { "value": { "@path": "/touched" } } },
                                        { "@call": "required", "args": { "value": { "@path": "/summary" } } }
                                    ]
                                }
                            },
                            "message": "need summary"
                        }
                    ]
                },
                {
                    "id": "btn_and",
                    "component": "Button",
                    "child": "lbl_and",
                    "action": { "event": { "name": "okAnd" } },
                    "@checks": [
                        {
                            "condition": {
                                "@call": "and",
                                "args": {
                                    "values": [
                                        { "@path": "/touched" },
                                        { "@call": "required", "args": { "value": { "@path": "/summary" } } }
                                    ]
                                }
                            },
                            "message": "need both"
                        }
                    ]
                },
                {
                    "id": "root",
                    "component": "Column",
                    "children": ["btn_or", "btn_and"]
                }
            ]
        }
    });
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &s, &create.to_string());
    assert!(out.is_empty(), "unexpected errors: {out:?}");

    let or_id = asm
        .runtime
        .node_component_id(&s, "logic_sf", &"btn_or".into())
        .unwrap();
    let and_id = asm
        .runtime
        .node_component_id(&s, "logic_sf", &"btn_and".into())
        .unwrap();
    assert!(
        !asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(or_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );
    assert!(
        asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(and_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );

    // touched=true, summary="" -> or fails (disabled), and fails (disabled)
    let u1 = asm.adapter.process_json(
        &mut asm.runtime,
        &s,
        &json!({
            "version": "1.0",
            "updateDataModel": { "surfaceId": "logic_sf", "path": "/touched", "value": true }
        })
        .to_string(),
    );
    assert!(u1.is_empty(), "update /touched failed: {u1:?}");
    assert!(
        asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(or_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );
    assert!(
        asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(and_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );

    // touched=true, summary="ok" -> both enabled
    let u2 = asm.adapter.process_json(
        &mut asm.runtime,
        &s,
        &json!({
            "version": "1.0",
            "updateDataModel": { "surfaceId": "logic_sf", "path": "/summary", "value": "ok" }
        })
        .to_string(),
    );
    assert!(u2.is_empty(), "update /summary failed: {u2:?}");
    assert!(
        !asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(or_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );
    assert!(
        !asm.runtime
            .surface_host(&s, "logic_sf")
            .unwrap()
            .get(and_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );
}

#[test]
fn renderer_rpc_resolves_arguments_in_session_and_rejects_nested_privilege_changes() {
    for mode in [A2uiValidationMode::Strict, A2uiValidationMode::Relaxed] {
        let (mut adapter, mut runtime, _) = setup_adapter_and_runtime(A2uiConfig {
            validation_mode: mode,
            ..Default::default()
        });
        let session = SessionId::from("rpc");
        let create = json!({"version":"1.0","createSurface":{"surfaceId":"a","catalogId":BASIC_CORE_V1_CATALOG_ID,"dataModel":{"secret":"local"}}});
        assert!(
            adapter
                .process_json(&mut runtime, &session, &create.to_string())
                .is_empty()
        );
        let call = |echo: Value| {
            json!({"version":"1.0","callRendererFunction":{
                "surfaceId":"a","functionCallId":"f",
                "callFunction":{"@call":"ping","catalogId":BASIC_CORE_V1_CATALOG_ID,"args":{"echo":echo}}
            }})
        };
        let mut send = |input: Value| {
            let out = adapter.process_json(&mut runtime, &session, &input.to_string());
            assert_eq!(out.len(), 1);
            let response: Value = serde_json::from_str(&out[0]).unwrap();
            assert_eq!(response["rendererFunctionResponse"]["functionCallId"], "f");
            response["rendererFunctionResponse"].clone()
        };
        assert_eq!(send(call(json!({"@path":"/secret"})))["value"], "local");
        assert_eq!(
            send(call(
                json!({"@call":"ping","args":{"echo":{"@path":"/secret"}}})
            ))["value"],
            "local"
        );
        let mut no_surface = call(json!({"@path":"/secret"}));
        no_surface["callRendererFunction"]
            .as_object_mut()
            .unwrap()
            .remove("surfaceId");
        assert_eq!(send(no_surface), json!({"functionCallId":"f","value":null}));
        let mut missing = call(json!("hello"));
        missing["callRendererFunction"]["surfaceId"] = json!("gone");
        assert_eq!(send(missing)["error"]["code"], "INVALID_FUNCTION_CALL");
        for invalid in [
            json!({"@call":"openUrl","args":{"url":"https://example.org"}}),
            json!({"@call":"formatNumber","args":{"value":1}}),
            json!({"@call":"ping","@unrecognized":true}),
            json!({"@path":"/secret","@call":"ping"}),
        ] {
            assert_eq!(
                send(call(invalid))["error"]["code"],
                "INVALID_FUNCTION_CALL"
            );
        }
        let mut unknown = call(json!("hello"));
        unknown["callRendererFunction"]["callFunction"]["future"] = json!(true);
        let response = send(unknown);
        if mode == A2uiValidationMode::Strict {
            assert_eq!(response["error"]["code"], "INVALID_FUNCTION_CALL");
        } else {
            assert_eq!(response["value"], "hello");
            assert!(
                adapter
                    .diagnostics()
                    .iter()
                    .any(|d| d.code == "RELAXED_IGNORED" && d.message.contains("future"))
            );
        }
    }
}

#[test]
fn malformed_agent_error_does_not_consume_an_in_flight_receipt() {
    let (mut adapter, mut runtime, _) = setup_adapter_and_runtime(A2uiConfig::default());
    let session = SessionId::from("receipts");
    let create = json!({"version":"1.0","createSurface":{
        "surfaceId":"a","catalogId":BASIC_CORE_V1_CATALOG_ID,
        "components":[{"id":"root","component":"Text","text":{"@call":"remoteLookup","args":{"k":"demo","limit":7}}}]
    }});
    let out = adapter.process_json(&mut runtime, &session, &create.to_string());
    let frame: Value = serde_json::from_str(&out[0]).unwrap();
    let rpc = &frame["callAgentFunction"];
    assert_eq!(rpc["callFunction"]["args"]["limit"], 7.0);
    let id = &rpc["functionCallId"];
    let bad = json!({"version":"1.0","agentFunctionResponse":{"functionCallId":id,"error":{"code":"X","message":"bad","extra":false}}});
    let out = adapter.process_json(&mut runtime, &session, &bad.to_string());
    let frame: Value = serde_json::from_str(&out[0]).unwrap();
    assert_eq!(&frame["error"]["functionCallId"], id);
    assert_eq!(frame["error"]["code"], "INVALID_FUNCTION_CALL");
    let good =
        json!({"version":"1.0","agentFunctionResponse":{"functionCallId":id,"value":"fresh"}});
    assert!(
        adapter
            .process_json(&mut runtime, &session, &good.to_string())
            .is_empty()
    );
    assert_eq!(display_text(&runtime, &session, "a", "root"), "fresh");
}
