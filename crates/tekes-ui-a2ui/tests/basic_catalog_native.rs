//! CPU integration tests for `#573` native `basic-core-v1` component catalog.
//!
//! Exercises the real public assembly entrypoint (`assemble_basic_core_v1`), real JSON
//! A2UI v1.0 envelopes, real `tekes-ui-controls` widgets, real `ContentHost` events,
//! and real outbound A2UI v1.0 envelopes (zero mocks for controls or host behavior).

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, A2uiConfig, A2uiValidationMode, BASIC_CORE_V1_CATALOG_ID,
    BASIC_ICON_GAPS, BasicCatalogHostPorts, OFFICIAL_BASIC_CATALOG_ID, OFFICIAL_BASIC_ICON_NAMES,
    PHASE1_SUPPORTED_COMPONENTS, PHASE2_3_DEFERRED_ITEMS, assemble_basic_core_v1,
    build_renderer_capabilities, map_basic_icon_name,
};
use tekes_ui_controls::composition::{
    Button, ComponentId, Content, ContentEvent, ContentRole, ListContent, StackContent,
    TextContent, TextFieldContent,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{
    DenyAllUrlPolicy, MediaAssetProvider, MediaRequestStatus, NodeKey, ResourceQuota, SessionId,
    SurfaceInstanceKey,
};
use tekes_ui_icons::Glyph;
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

// ---------------------------------------------------------------------------
// Minimal CPU text renderer (drives real ContentHost layout & paint)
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

#[derive(Debug, Default)]
struct RecordingMediaProvider {
    requests: Vec<(String, String)>,
}

#[derive(Debug)]
struct RecordingMediaHandle(Arc<Mutex<RecordingMediaProvider>>);

impl MediaAssetProvider for RecordingMediaHandle {
    fn request_media(&mut self, surface: &SurfaceInstanceKey, url: &str) -> MediaRequestStatus {
        if let Ok(mut guard) = self.0.lock() {
            guard
                .requests
                .push((surface.surface_id.clone(), url.to_owned()));
        }
        MediaRequestStatus::Pending
    }
}

fn default_ports() -> BasicCatalogHostPorts {
    BasicCatalogHostPorts {
        url_opener: Arc::new(Mutex::new(Box::new(DenyAllUrlPolicy))),
        ..BasicCatalogHostPorts::default()
    }
}

fn render_all_themes(
    runtime: &mut tekes_ui_dynamic::DynamicRuntime,
    session: &SessionId,
    surface_id: &str,
) {
    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 640.0, 480.0);
    for theme in Theme::ALL {
        let mut scene = Scene::default();
        runtime
            .render_surface(
                session,
                surface_id,
                &mut scene,
                &mut text,
                frame,
                frame,
                Palette::from(theme),
            )
            .unwrap_or_else(|e| panic!("render failed for theme {theme:?}: {e}"));
    }
}

fn send_json(
    asm: &mut tekes_ui_a2ui::BasicCoreAssembly,
    session: &SessionId,
    msg: Value,
) -> Vec<Value> {
    asm.adapter
        .process_json(&mut asm.runtime, session, &msg.to_string())
        .into_iter()
        .map(|s| serde_json::from_str(&s).expect("valid outbound JSON"))
        .collect()
}

fn find_inner_text(content: &Content) -> Option<String> {
    content
        .component::<TextContent>()
        .map(|t| t.text().to_owned())
}

// ---------------------------------------------------------------------------
// 1. Icon mapping & capabilities honesty
// ---------------------------------------------------------------------------

#[test]
fn all_59_official_basic_icons_resolve_to_valid_glyphs_and_svg_path_rejected() {
    assert_eq!(OFFICIAL_BASIC_ICON_NAMES.len(), 59);
    for name in OFFICIAL_BASIC_ICON_NAMES {
        let mapping = map_basic_icon_name(name);
        let glyph_name = mapping.canonical_glyph_name();
        assert!(
            Glyph::named(glyph_name).is_some(),
            "A2UI icon '{name}' mapped to missing glyph '{glyph_name}'"
        );
    }
    for &(gap_name, _reason) in BASIC_ICON_GAPS {
        assert!(
            OFFICIAL_BASIC_ICON_NAMES.contains(&gap_name),
            "gap entry '{gap_name}' not in official icon list"
        );
        assert!(
            map_basic_icon_name(gap_name).is_gap(),
            "gap entry '{gap_name}' must be flagged IconMapping::GapFallback"
        );
    }

    // Icon.name.svgPath must be rejected by default security policy.
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let session = SessionId::from("sess-icon");
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "icons",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID
                }
            })
        )
        .is_empty()
    );
    let errs = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "icons",
                "components": [{
                    "id": "root",
                    "component": "Icon",
                    "name": { "svgPath": "M0 0 L10 10" }
                }]
            }
        }),
    );
    assert_eq!(errs.len(), 1, "expected svgPath rejection: {errs:?}");
    assert!(errs[0].get("error").is_some(), "expected error envelope");
}

#[test]
fn capabilities_advertise_only_basic_core_v1_never_official_basic_id() {
    let cfg = A2uiConfig::default();
    let caps = build_renderer_capabilities(&cfg, &[BASIC_CORE_V1_CATALOG_ID.to_owned()], &[], None)
        .expect("build caps");
    let val = serde_json::to_value(caps).expect("serialize caps");
    let ids = val["1.0"]["supportedCatalogIds"]
        .as_array()
        .expect("ids array");
    assert!(ids.iter().any(|v| v == BASIC_CORE_V1_CATALOG_ID));
    assert!(
        !ids.iter().any(|v| v == OFFICIAL_BASIC_CATALOG_ID),
        "partial adapter must never advertise official Basic Catalog ID"
    );
    assert_eq!(PHASE1_SUPPORTED_COMPONENTS.len(), 15);
    assert!(!PHASE2_3_DEFERRED_ITEMS.is_empty());

    // Even if a caller asks to advertise OFFICIAL_BASIC_CATALOG_ID, it is filtered out.
    let caps_filtered =
        build_renderer_capabilities(&cfg, &[OFFICIAL_BASIC_CATALOG_ID.to_owned()], &[], None)
            .expect("build filtered caps");
    let val_filtered = serde_json::to_value(caps_filtered).expect("serialize");
    assert_eq!(val_filtered["1.0"]["supportedCatalogIds"], json!([]));
}

// ---------------------------------------------------------------------------
// 2. Full native form roundtrip (controls + @checks + IME + outbound action)
// ---------------------------------------------------------------------------

#[test]
fn full_native_form_roundtrip_with_checks_ime_and_all_themes() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig {
            validation_mode: A2uiValidationMode::Strict,
            ..A2uiConfig::default()
        },
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let session = SessionId::from("sess-form");

    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "form",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "sendDataModel": true
                }
            })
        )
        .is_empty()
    );
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "form",
                    "path": "/",
                    "value": {
                        "name": "Alice",
                        "notes": "Initial",
                        "count": "2",
                        "agree": true,
                        "volume": 50,
                        "choice": ["a"],
                        "multi": ["x"]
                    }
                }
            })
        )
        .is_empty()
    );
    let out = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "form",
                "components": [
                    {
                        "id": "root",
                        "component": "Column",
                        "children": ["name_field", "notes_field", "count_field", "agree_cb", "vol_slider", "single_pick", "multi_pick", "submit_btn"]
                    },
                    {
                        "id": "name_field",
                        "component": "TextField",
                        "label": "Name",
                        "value": { "@path": "/name" },
                        "variant": "shortText"
                    },
                    {
                        "id": "notes_field",
                        "component": "TextField",
                        "label": "Notes",
                        "value": { "@path": "/notes" },
                        "variant": "longText"
                    },
                    {
                        "id": "count_field",
                        "component": "TextField",
                        "label": "Count",
                        "value": { "@path": "/count" },
                        "variant": "number"
                    },
                    {
                        "id": "agree_cb",
                        "component": "CheckBox",
                        "label": "Agree",
                        "value": { "@path": "/agree" }
                    },
                    {
                        "id": "vol_slider",
                        "component": "Slider",
                        "label": "Volume",
                        "min": 0,
                        "max": 100,
                        "steps": 10,
                        "value": { "@path": "/volume" }
                    },
                    {
                        "id": "single_pick",
                        "component": "ChoicePicker",
                        "label": "Tier",
                        "variant": "mutuallyExclusive",
                        "options": [
                            { "label": "Alpha", "value": "a" },
                            { "label": "Beta", "value": "b" }
                        ],
                        "value": { "@path": "/choice" }
                    },
                    {
                        "id": "multi_pick",
                        "component": "ChoicePicker",
                        "label": "Tags",
                        "variant": "multipleSelection",
                        "options": [
                            { "label": "Tag X", "value": "x" },
                            { "label": "Tag Y", "value": "y" }
                        ],
                        "value": { "@path": "/multi" }
                    },
                    {
                        "id": "submit_label",
                        "component": "Text",
                        "text": "Submit"
                    },
                    {
                        "id": "submit_btn",
                        "component": "Button",
                        "child": "submit_label",
                        "variant": "primary",
                        "action": {
                            "event": {
                                "name": "submit_form",
                                "context": {
                                    "name": { "@path": "/name" },
                                    "agree": { "@path": "/agree" }
                                }
                            }
                        },
                        "@checks": [
                            {
                                "condition": {
                                    "@call": "required",
                                    "args": { "value": { "@path": "/name" } }
                                },
                                "message": "Name is required"
                            }
                        ]
                    }
                ]
            }
        }),
    );
    assert!(out.is_empty(), "unexpected errors building form: {out:?}");

    // Render across all 4 themes via real ContentHost.
    render_all_themes(&mut asm.runtime, &session, "form");

    // Interactive two-way checks via real ContentHost events:
    // 1. CheckBox Space toggle -> /agree becomes false
    let agree_id = asm
        .runtime
        .node_component_id(&session, "form", &NodeKey::from("agree_cb"))
        .expect("agree_cb mounted");
    asm.runtime
        .surface_host_mut(&session, "form")
        .unwrap()
        .focus(Some(agree_id), true);
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Space,
            down: true,
        },
    );
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Space,
            down: false,
        },
    );
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    assert_eq!(
        dm["surfaces"]["form"]["agree"],
        json!(false),
        "CheckBox Space should update /agree to false"
    );

    // The numeric editor shares the same decorated owner and still commits
    // its original stepper value back through the binding.
    let count_id = asm
        .runtime
        .node_component_id(&session, "form", &NodeKey::from("count_field"))
        .unwrap();
    asm.runtime
        .surface_host_mut(&session, "form")
        .unwrap()
        .focus(Some(count_id), true);
    for down in [true, false] {
        let _ = asm.adapter.dispatch_event_json(
            &mut asm.runtime,
            &session,
            "form",
            &ContentEvent::Key {
                key: ControlKey::Up,
                down,
            },
        );
    }
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    assert_eq!(dm["surfaces"]["form"]["count"].as_f64(), Some(3.));

    // 2. Slider Right arrow -> /volume increments from 50 to 60 (step = 100 / 10 = 10)
    let slider_id = asm
        .runtime
        .node_component_id(&session, "form", &NodeKey::from("vol_slider"))
        .expect("vol_slider mounted");
    asm.runtime
        .surface_host_mut(&session, "form")
        .unwrap()
        .focus(Some(slider_id), true);
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Right,
            down: true,
        },
    );
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Right,
            down: false,
        },
    );
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    assert_eq!(
        dm["surfaces"]["form"]["volume"].as_f64().unwrap(),
        60.0,
        "Slider Right should increment /volume from 50 to 60"
    );

    // 3. ChoicePicker (mutuallyExclusive -> real RadioGroupContent child) Down arrow -> /choice becomes ["b"]
    let radio_id = {
        let host = asm.runtime.surface_host(&session, "form").unwrap();
        let nodes = host.semantics();
        nodes
            .iter()
            .find(|n| n.semantics.role == ContentRole::RadioGroup)
            .map(|n| n.id)
            .expect("RadioGroup child inside single_pick")
    };
    asm.runtime
        .surface_host_mut(&session, "form")
        .unwrap()
        .focus(Some(radio_id), true);
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Down,
            down: true,
        },
    );
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    assert_eq!(
        dm["surfaces"]["form"]["choice"],
        json!(["b"]),
        "ChoicePicker RadioGroup Down should update /choice to [\"b\"]"
    );

    // IME preedit defers remote patch; Escape cancels composition and flushes remote text.
    let name_id: ComponentId = asm
        .runtime
        .node_component_id(&session, "form", &NodeKey::from("name_field"))
        .expect("name_field mounted");
    asm.runtime
        .surface_host_mut(&session, "form")
        .unwrap()
        .focus(Some(name_id), true);
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Preedit {
            text: "ni".to_owned(),
            selection: 2..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        },
    );
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "form",
                    "path": "/name",
                    "value": "RemoteName"
                }
            })
        )
        .is_empty()
    );
    // Cancel IME with Escape -> pending remote text flushes into real TextFieldContent.
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        },
    );
    let host = asm.runtime.surface_host(&session, "form").unwrap();
    let tf = host
        .get(name_id)
        .unwrap()
        .component::<TextFieldContent>()
        .expect("TextFieldContent");
    assert_eq!(tf.text(), "RemoteName");

    // Clear name -> @checks fails and disables submit button.
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "form",
                    "path": "/name",
                    "value": ""
                }
            })
        )
        .is_empty()
    );
    let btn_id = asm
        .runtime
        .node_component_id(&session, "form", &NodeKey::from("submit_btn"))
        .expect("submit_btn mounted");
    let host = asm.runtime.surface_host(&session, "form").unwrap();
    assert!(
        host.get(btn_id)
            .unwrap()
            .component::<Button>()
            .expect("Button")
            .is_disabled(),
        "submit button must be disabled when required check fails"
    );

    // Restore valid name -> button enabled -> real activation emits A2UI action + data model.
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "form",
                    "path": "/name",
                    "value": "Bob"
                }
            })
        )
        .is_empty()
    );
    let host = asm.runtime.surface_host_mut(&session, "form").unwrap();
    assert!(
        !host
            .get(btn_id)
            .unwrap()
            .component::<Button>()
            .expect("Button")
            .is_disabled()
    );
    host.focus(Some(btn_id), true);
    let mut events = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        },
    );
    events.extend(asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        "form",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        },
    ));
    let action_frame = events
        .iter()
        .find_map(|raw| {
            let v: Value = serde_json::from_str(raw).ok()?;
            v.get("action").cloned()
        })
        .expect("expected outbound A2UI action envelope");
    assert_eq!(action_frame["name"], "submit_form");
    assert_eq!(action_frame["surfaceId"], "form");
    assert_eq!(action_frame["context"]["name"], "Bob");
    assert_eq!(action_frame["context"]["agree"], false);

    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    assert_eq!(dm["surfaces"]["form"]["name"], "Bob");
}

// ---------------------------------------------------------------------------
// 3. Containers, Markdown sanitization, and template mount preservation
// ---------------------------------------------------------------------------

#[test]
fn containers_markdown_sanitization_and_template_mount_preservation() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let session = SessionId::from("sess-layout");

    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "layout",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID
                }
            })
        )
        .is_empty()
    );
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "layout",
                    "path": "/",
                    "value": {
                        "rows": [
                            { "id": "r1", "title": "First" },
                            { "id": "r2", "title": "Second" }
                        ]
                    }
                }
            })
        )
        .is_empty()
    );
    let out = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "layout",
                "components": [
                    { "id": "root", "component": "Column", "children": ["md_text", "card", "tabs", "divider", "modal", "hlist", "vlist"] },
                    { "id": "md_text", "component": "Text", "variant": "caption", "text": "Hello <script>alert(1)</script> ![x](https://evil.example/p.png) [docs](https://ok.example)" },
                    { "id": "card_body", "component": "Text", "text": "Inside Card" },
                    { "id": "card", "component": "Card", "child": "card_body" },
                    { "id": "tab1", "component": "Text", "text": "Tab One Body" },
                    { "id": "tab2", "component": "Text", "text": "Tab Two Body" },
                    {
                        "id": "tabs",
                        "component": "Tabs",
                        "tabs": [
                            { "title": "One", "child": "tab1" },
                            { "title": "Two", "child": "tab2" }
                        ]
                    },
                    { "id": "divider", "component": "Divider", "axis": "horizontal" },
                    { "id": "m_trig_lbl", "component": "Text", "text": "Open" },
                    { "id": "m_trig", "component": "Button", "child": "m_trig_lbl", "action": { "event": { "name": "noop" } } },
                    { "id": "m_body", "component": "Text", "text": "Modal Body" },
                    { "id": "modal", "component": "Modal", "trigger": "m_trig", "content": "m_body" },
                    { "id": "h1", "component": "Text", "text": "H1" },
                    { "id": "h2", "component": "Text", "text": "H2" },
                    { "id": "hlist", "component": "List", "direction": "horizontal", "children": ["h1", "h2"] },
                    { "id": "row_tpl", "component": "Text", "text": { "@path": "title" } },
                    { "id": "vlist", "component": "List", "direction": "vertical", "children": { "componentId": "row_tpl", "path": "/rows" } }
                ]
            }
        }),
    );
    assert!(out.is_empty(), "unexpected layout errors: {out:?}");
    render_all_themes(&mut asm.runtime, &session, "layout");

    // Verify Markdown & HTML sanitization.
    let md_id = asm
        .runtime
        .node_component_id(&session, "layout", &NodeKey::from("md_text"))
        .unwrap();
    let host = asm.runtime.surface_host(&session, "layout").unwrap();
    let sanitized = find_inner_text(host.get(md_id).unwrap()).expect("md_text");
    assert!(!sanitized.contains("<script>"));
    assert!(!sanitized.contains("!["));
    assert!(
        sanitized.contains("docs"),
        "link label should remain: {sanitized}"
    );
    assert!(
        !sanitized.contains("https://ok.example"),
        "raw link URL stripped: {sanitized}"
    );

    // Horizontal list uses real StackContent; vertical list uses real ListContent.
    let hlist_id = asm
        .runtime
        .node_component_id(&session, "layout", &NodeKey::from("hlist"))
        .unwrap();
    let vlist_id = asm
        .runtime
        .node_component_id(&session, "layout", &NodeKey::from("vlist"))
        .unwrap();
    assert!(
        host.get(hlist_id)
            .unwrap()
            .component::<StackContent>()
            .is_some()
    );
    let md_mount_before = host.get(md_id).unwrap().mount_identity();
    let vlist = host
        .get(vlist_id)
        .unwrap()
        .component::<ListContent>()
        .unwrap();
    assert_eq!(vlist.items().len(), 2);
    let r1_mount_before = vlist.items()[0].mount_identity();
    let r2_mount_before = vlist.items()[1].mount_identity();

    // Step A: pure tail append on keyless A2UI template preserves existing row & sibling mounts.
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "layout",
                    "path": "/rows",
                    "value": [
                        { "id": "r1", "title": "First" },
                        { "id": "r2", "title": "Second" },
                        { "id": "r3", "title": "Third" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let host = asm.runtime.surface_host(&session, "layout").unwrap();
    assert_eq!(host.get(md_id).unwrap().mount_identity(), md_mount_before);
    let vlist = host
        .get(vlist_id)
        .unwrap()
        .component::<ListContent>()
        .unwrap();
    assert_eq!(vlist.items().len(), 3);
    assert_eq!(vlist.items()[0].mount_identity(), r1_mount_before);
    assert_eq!(vlist.items()[1].mount_identity(), r2_mount_before);
    let texts: Vec<String> = vlist.items().iter().filter_map(find_inner_text).collect();
    assert_eq!(texts, vec!["First", "Second", "Third"]);

    // Step B: keyless reorder/update bumps epoch and remounts rows (preventing stale state
    // misattribution across rows), while unrelated sibling mounts stay stable.
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateDataModel": {
                    "surfaceId": "layout",
                    "path": "/rows",
                    "value": [
                        { "id": "r2", "title": "Second (reordered)" },
                        { "id": "r1", "title": "First" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let host = asm.runtime.surface_host(&session, "layout").unwrap();
    assert_eq!(host.get(md_id).unwrap().mount_identity(), md_mount_before);
    let vlist = host
        .get(vlist_id)
        .unwrap()
        .component::<ListContent>()
        .unwrap();
    assert_eq!(vlist.items().len(), 2);
    assert_ne!(vlist.items()[0].mount_identity(), r1_mount_before);
    assert_ne!(vlist.items()[1].mount_identity(), r2_mount_before);
    let texts: Vec<String> = vlist.items().iter().filter_map(find_inner_text).collect();
    assert_eq!(texts, vec!["Second (reordered)", "First"]);
}

// ---------------------------------------------------------------------------
// 4. Security rejections & MediaAssetProvider boundary
// ---------------------------------------------------------------------------

#[test]
fn security_rejections_obscured_chips_nested_interactive_and_media_guard() {
    let media_rec = Arc::new(Mutex::new(RecordingMediaProvider::default()));
    let ports = BasicCatalogHostPorts {
        media_provider: Arc::new(Mutex::new(Box::new(RecordingMediaHandle(Arc::clone(
            &media_rec,
        ))))),
        ..default_ports()
    };
    let mut asm = assemble_basic_core_v1(A2uiConfig::default(), ResourceQuota::default(), ports)
        .expect("assemble");
    let session = SessionId::from("sess-sec");
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "sec",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID
                }
            })
        )
        .is_empty()
    );

    // 1. obscured TextField must be rejected (never plaintext fallback).
    let errs = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "sec",
                "components": [{
                    "id": "root",
                    "component": "TextField",
                    "label": "Password",
                    "variant": "obscured"
                }]
            }
        }),
    );
    assert_eq!(errs.len(), 1);
    assert!(errs[0].get("error").is_some());

    // 2. ChoicePicker chips must be rejected.
    let errs = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "sec",
                "components": [{
                    "id": "root",
                    "component": "ChoicePicker",
                    "label": "Tags",
                    "displayStyle": "chips",
                    "options": [{ "label": "A", "value": "a" }]
                }]
            }
        }),
    );
    assert_eq!(errs.len(), 1);
    assert!(errs[0].get("error").is_some());

    // 3. Nested interactive child inside Button must be rejected.
    // CheckBox requires label and value in strict schema.
    let errs = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "sec",
                "components": [
                    { "id": "cb", "component": "CheckBox", "label": "Inner", "value": false },
                    { "id": "root", "component": "Button", "child": "cb", "action": { "event": { "name": "go" } } }
                ]
            }
        }),
    );
    assert_eq!(errs.len(), 1);
    assert!(errs[0].get("error").is_some());

    // 4. Image uses MediaAssetProvider for safe https URL and blocks unsafe URL without calling provider.
    let out = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "sec",
                "components": [
                    { "id": "root", "component": "Column", "children": ["img_ok", "img_bad"] },
                    { "id": "img_ok", "component": "Image", "url": "https://cdn.example.com/pic.png", "description": "Safe" },
                    { "id": "img_bad", "component": "Image", "url": "javascript:alert(1)?secret=token", "description": "Bad" }
                ]
            }
        }),
    );
    assert!(
        out.is_empty(),
        "valid surface with blocked image should degrade safely: {out:?}"
    );
    let requests = media_rec.lock().unwrap().requests.clone();
    assert_eq!(
        requests,
        vec![(
            "sec".to_owned(),
            "https://cdn.example.com/pic.png".to_owned()
        )],
        "only safe https URL may reach MediaAssetProvider"
    );
    let blocked = asm.adapter.blocked_urls();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].code, "URL_BLOCKED");
    assert!(
        !format!("{:?}", blocked[0]).contains("secret=token"),
        "blocked URL diagnostic must redact query secrets"
    );
    render_all_themes(&mut asm.runtime, &session, "sec");
    let img_bad_id = asm
        .runtime
        .node_component_id(&session, "sec", &NodeKey::from("img_bad"))
        .unwrap();
    let sem_nodes = asm
        .runtime
        .surface_host(&session, "sec")
        .unwrap()
        .semantics();
    let img_sem = sem_nodes
        .iter()
        .find(|n| n.id == img_bad_id)
        .expect("img_bad in semantics");
    assert_eq!(img_sem.semantics.role, ContentRole::Image);
}

// ---------------------------------------------------------------------------
// 5. Explicit @accessibility overrides
// ---------------------------------------------------------------------------

#[test]
fn accessibility_overrides_propagate_label_description_and_hidden() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let session = SessionId::from("sess-a11y");
    assert!(
        send_json(
            &mut asm,
            &session,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "a11y",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID
                }
            })
        )
        .is_empty()
    );
    let out = send_json(
        &mut asm,
        &session,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "a11y",
                "components": [
                    { "id": "root", "component": "Column", "children": ["labeled", "hidden_node"] },
                    {
                        "id": "labeled",
                        "component": "Text",
                        "text": "Visible",
                        "@accessibility": {
                            "label": "Custom Accessible Name",
                            "description": "Custom Accessible Description"
                        }
                    },
                    {
                        "id": "hidden_node",
                        "component": "Text",
                        "text": "Decorative",
                        "@accessibility": {
                            "hidden": true
                        }
                    }
                ]
            }
        }),
    );
    assert!(out.is_empty(), "unexpected a11y errors: {out:?}");
    render_all_themes(&mut asm.runtime, &session, "a11y");
    let host = asm.runtime.surface_host(&session, "a11y").unwrap();
    let labeled_id = asm
        .runtime
        .node_component_id(&session, "a11y", &NodeKey::from("labeled"))
        .unwrap();
    let hidden_id = asm
        .runtime
        .node_component_id(&session, "a11y", &NodeKey::from("hidden_node"))
        .unwrap();

    let sem_nodes = host.semantics();
    let labeled = sem_nodes
        .iter()
        .find(|n| n.id == labeled_id)
        .expect("labeled node must be exposed in semantics");
    assert_eq!(labeled.semantics.name, "Custom Accessible Name");
    assert_eq!(
        labeled.semantics.description.as_deref(),
        Some("Custom Accessible Description")
    );
    assert!(
        !sem_nodes.iter().any(|n| n.id == hidden_id),
        "hidden_node must be excluded from ContentHost::semantics()"
    );
}

// ---------------------------------------------------------------------------
// 6. #573 Repair Regressions (native6 geometry, flex, filterable picker, Image, hot updates)
// ---------------------------------------------------------------------------

fn node_frame(
    runtime: &mut tekes_ui_dynamic::DynamicRuntime,
    session: &SessionId,
    surface_id: &str,
    node: &str,
) -> Rect {
    render_all_themes(runtime, session, surface_id);
    let id = runtime
        .node_component_id(session, surface_id, &NodeKey::from(node))
        .expect("node id");
    runtime
        .surface_host(session, surface_id)
        .unwrap()
        .semantics()
        .iter()
        .find(|n| n.id == id)
        .expect("node in semantics")
        .frame
}

#[test]
fn row_justify_and_align_hot_update_preserves_mounts() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let s = SessionId::from("sess-row");
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "lay",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [
                        { "id": "root", "component": "Row", "children": ["t", "tall"], "justify": "start", "align": "start" },
                        { "id": "t", "component": "Text", "text": "abc" },
                        { "id": "tall", "component": "Image", "url": "https://example.com/t.png", "variant": "smallFeature", "description": "tall" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let t_id = asm
        .runtime
        .node_component_id(&s, "lay", &NodeKey::from("t"))
        .unwrap();
    let mount_before = asm
        .runtime
        .surface_host(&s, "lay")
        .unwrap()
        .get(t_id)
        .unwrap()
        .mount_identity();
    let left = node_frame(&mut asm.runtime, &s, "lay", "t");

    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateComponents": {
                    "surfaceId": "lay",
                    "components": [
                        { "id": "root", "component": "Row", "children": ["t", "tall"], "justify": "center", "align": "center" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let mid = node_frame(&mut asm.runtime, &s, "lay", "t");
    assert!(mid.origin.x > left.origin.x + 100.0, "{left:?} -> {mid:?}");
    assert!(mid.origin.y > left.origin.y + 10.0, "{left:?} -> {mid:?}");

    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateComponents": {
                    "surfaceId": "lay",
                    "components": [
                        { "id": "root", "component": "Row", "children": ["t", "tall"], "justify": "end", "align": "end" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let right = node_frame(&mut asm.runtime, &s, "lay", "t");
    assert!(
        right.origin.x > mid.origin.x + 100.0,
        "{mid:?} -> {right:?}"
    );
    assert!(right.origin.y > mid.origin.y + 10.0, "{mid:?} -> {right:?}");
    let mount_after = asm
        .runtime
        .surface_host(&s, "lay")
        .unwrap()
        .get(t_id)
        .unwrap()
        .mount_identity();
    assert_eq!(
        mount_before, mount_after,
        "in-place Row update must preserve child mount"
    );
}

#[test]
fn single_flexible_sibling_expands_and_rejects_invalid_flex() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let s = SessionId::from("sess-flex");
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "fx",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [
                        { "id": "root", "component": "Row", "children": ["t", "s"] },
                        { "id": "t", "component": "Text", "text": "abc", "weight": 1 },
                        { "id": "s", "component": "Text", "text": "end" }
                    ]
                }
            })
        )
        .is_empty()
    );
    let pos = node_frame(&mut asm.runtime, &s, "fx", "s");
    assert!(
        pos.origin.x > 320.0,
        "weighted sibling must push 'end' past 320px, got {pos:?}"
    );

    // Reject multi-weight siblings
    let multi = send_json(
        &mut asm,
        &s,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "fx_bad_multi",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Row", "children": ["a", "b"] },
                    { "id": "a", "component": "Text", "text": "a", "weight": 1 },
                    { "id": "b", "component": "Text", "text": "b", "weight": 2 }
                ]
            }
        }),
    );
    assert!(!multi.is_empty(), "multi-weight siblings must be rejected");

    // Reject spaceAround justify
    let bad_justify = send_json(
        &mut asm,
        &s,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "fx_bad_justify",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Row", "children": ["a"], "justify": "spaceAround" },
                    { "id": "a", "component": "Text", "text": "a" }
                ]
            }
        }),
    );
    assert!(
        !bad_justify.is_empty(),
        "spaceAround justify must be rejected"
    );

    // Reject weight <= 0
    let bad_weight = send_json(
        &mut asm,
        &s,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "fx_bad_weight",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [
                    { "id": "root", "component": "Row", "children": ["a"] },
                    { "id": "a", "component": "Text", "text": "a", "weight": 0 }
                ]
            }
        }),
    );
    assert!(!bad_weight.is_empty(), "weight <= 0 must be rejected");

    // Reject weight on template node
    let bad_tpl = send_json(
        &mut asm,
        &s,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "fx_bad_tpl",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "dataModel": { "items": [{ "t": "x" }, { "t": "y" }] },
                "components": [
                    { "id": "root", "component": "Column", "children": { "componentId": "row_t", "path": "/items" } },
                    { "id": "row_t", "component": "Text", "text": { "@path": "t" }, "weight": 1 }
                ]
            }
        }),
    );
    assert!(!bad_tpl.is_empty(), "template node weight must be rejected");
}

#[test]
fn choice_picker_filterable_rebuilds_options_and_preserves_hidden_selection() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let s = SessionId::from("sess-cp");
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "cp",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "sendDataModel": true,
                    "dataModel": { "sel": ["a"] },
                    "components": [
                        {
                            "id": "root",
                            "component": "ChoicePicker",
                            "label": "选择",
                            "variant": "multipleSelection",
                            "options": [
                                { "label": "甲原值", "value": "a" },
                                { "label": "旧项", "value": "b" }
                            ],
                            "value": { "@path": "/sel" },
                            "filterable": true
                        }
                    ]
                }
            })
        )
        .is_empty()
    );
    render_all_themes(&mut asm.runtime, &s, "cp");
    let tree_before = format!(
        "{:?}",
        asm.runtime.surface_host(&s, "cp").unwrap().semantics()
    );
    assert!(
        tree_before.contains("选择"),
        "visible group label missing: {tree_before}"
    );
    assert!(
        tree_before.contains("旧项"),
        "initial option missing: {tree_before}"
    );
    assert!(
        tree_before.contains("筛选"),
        "filterable SearchField missing: {tree_before}"
    );

    // Filter using the real SearchFieldContent so "甲原值" (value "a") is hidden.
    let search_id = asm
        .runtime
        .surface_host(&s, "cp")
        .unwrap()
        .semantics()
        .into_iter()
        .find(|n| n.semantics.name.contains("筛选"))
        .expect("SearchField node")
        .id;
    asm.runtime
        .surface_host_mut(&s, "cp")
        .unwrap()
        .focus(Some(search_id), true);
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &s,
        "cp",
        &ContentEvent::Commit {
            text: "旧项".to_owned(),
            replacement: None,
        },
    );
    render_all_themes(&mut asm.runtime, &s, "cp");
    let tree_filtered = format!(
        "{:?}",
        asm.runtime.surface_host(&s, "cp").unwrap().semantics()
    );
    assert!(
        tree_filtered.contains("旧项") && !tree_filtered.contains("甲原值"),
        "filter query '旧项' must hide '甲原值': {tree_filtered}"
    );
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &s);
    assert_eq!(
        dm["surfaces"]["cp"]["sel"],
        json!(["a"]),
        "filtering out selected option 'a' must preserve hidden selection in data model"
    );

    // Dynamic options update must refresh ContentHost::semantics().
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateComponents": {
                    "surfaceId": "cp",
                    "components": [
                        {
                            "id": "root",
                            "component": "ChoicePicker",
                            "label": "选择",
                            "variant": "multipleSelection",
                            "options": [
                                { "label": "甲原值", "value": "a" },
                                { "label": "新选项", "value": "c" }
                            ],
                            "value": { "@path": "/sel" },
                            "filterable": true
                        }
                    ]
                }
            })
        )
        .is_empty()
    );
    render_all_themes(&mut asm.runtime, &s, "cp");
    let tree_after = format!(
        "{:?}",
        asm.runtime.surface_host(&s, "cp").unwrap().semantics()
    );
    assert!(
        tree_after.contains("新选项") && !tree_after.contains("旧项"),
        "option name not refreshed: {tree_after}"
    );

    // Reject chips on update
    let chips_err = send_json(
        &mut asm,
        &s,
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": "cp",
                "components": [
                    {
                        "id": "root",
                        "component": "ChoicePicker",
                        "label": "选择",
                        "displayStyle": "chips",
                        "options": [{ "label": "新选项", "value": "c" }],
                        "value": []
                    }
                ]
            }
        }),
    );
    assert!(
        !chips_err.is_empty(),
        "chips displayStyle must be rejected on update"
    );
}

#[test]
fn image_adapter_variants_fit_placeholder_and_blocked_url() {
    let media_log = Arc::new(Mutex::new(RecordingMediaProvider::default()));
    let ports = BasicCatalogHostPorts {
        media_provider: Arc::new(Mutex::new(Box::new(RecordingMediaHandle(Arc::clone(
            &media_log,
        ))))),
        ..default_ports()
    };
    let mut asm = assemble_basic_core_v1(A2uiConfig::default(), ResourceQuota::default(), ports)
        .expect("assemble");
    let s = SessionId::from("sess-img");

    // Unsupported avatar and fill rejected.
    assert!(
        !send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "img_avatar",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [{ "id": "root", "component": "Image", "url": "https://example.com/a.png", "variant": "avatar" }]
                }
            })
        )
        .is_empty()
    );
    assert!(
        !send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "img_fill",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [{ "id": "root", "component": "Image", "url": "https://example.com/a.png", "fit": "fill" }]
                }
            })
        )
        .is_empty()
    );

    // Valid mediumFeature + cover paints non-empty Gold7 placeholder quad.
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "img_ok",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [
                        {
                            "id": "root",
                            "component": "Image",
                            "url": "https://example.com/pic.png",
                            "description": "示意图",
                            "fit": "cover",
                            "variant": "mediumFeature"
                        }
                    ]
                }
            })
        )
        .is_empty()
    );
    let mut scene = Scene::default();
    let mut text = CpuTextHost;
    asm.runtime
        .render_surface(
            &s,
            "img_ok",
            &mut scene,
            &mut text,
            Rect::new(0.0, 0.0, 320.0, 240.0),
            Rect::new(0.0, 0.0, 320.0, 240.0),
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
    assert!(!scene.is_empty(), "placeholder must paint a Gold7 quad");
    assert_eq!(media_log.lock().unwrap().requests.len(), 1);

    // Blocked URL never invokes media_provider.
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "img_blk",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "components": [
                        {
                            "id": "root",
                            "component": "Image",
                            "url": "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
                            "description": "blocked"
                        }
                    ]
                }
            })
        )
        .is_empty()
    );
    assert_eq!(
        media_log.lock().unwrap().requests.len(),
        1,
        "blocked URL must never invoke media provider"
    );
}

#[test]
fn container_and_control_hot_updates_reflect_changes() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .expect("assemble");
    let s = SessionId::from("sess-upd");
    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "createSurface": {
                    "surfaceId": "upd",
                    "catalogId": BASIC_CORE_V1_CATALOG_ID,
                    "dataModel": { "txt": "hello", "chk": false, "num": 2 },
                    "components": [
                        { "id": "root", "component": "Column", "children": ["hd", "div", "tabs", "chk", "sld", "tf"] },
                        { "id": "hd", "component": "Text", "text": "旧标题", "variant": "body" },
                        { "id": "div", "component": "Divider", "axis": "horizontal" },
                        {
                            "id": "tabs",
                            "component": "Tabs",
                            "tabs": [{ "title": "标签一", "child": "p1" }]
                        },
                        { "id": "p1", "component": "Text", "text": "面板" },
                        { "id": "chk", "component": "CheckBox", "label": "旧勾选", "value": { "@path": "/chk" } },
                        { "id": "sld", "component": "Slider", "label": "滑块", "min": 0, "max": 10, "value": { "@path": "/num" }, "steps": 10 },
                        { "id": "tf", "component": "TextField", "label": "输入", "value": { "@path": "/txt" }, "variant": "shortText" }
                    ]
                }
            })
        )
        .is_empty()
    );
    render_all_themes(&mut asm.runtime, &s, "upd");

    assert!(
        send_json(
            &mut asm,
            &s,
            json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateComponents": {
                    "surfaceId": "upd",
                    "components": [
                        { "id": "hd", "component": "Text", "text": "新标题", "variant": "h2" },
                        { "id": "div", "component": "Divider", "axis": "vertical" },
                        {
                            "id": "tabs",
                            "component": "Tabs",
                            "tabs": [{ "title": "标签改名", "child": "p1" }]
                        },
                        { "id": "chk", "component": "CheckBox", "label": "新勾选", "value": { "@path": "/chk" } },
                        { "id": "sld", "component": "Slider", "label": "滑块", "min": 0, "max": 20, "value": { "@path": "/num" }, "steps": 20 },
                        { "id": "tf", "component": "TextField", "label": "输入", "value": { "@path": "/txt" }, "variant": "longText" }
                    ]
                }
            })
        )
        .is_empty()
    );
    render_all_themes(&mut asm.runtime, &s, "upd");
    let sem = format!(
        "{:?}",
        asm.runtime.surface_host(&s, "upd").unwrap().semantics()
    );
    assert!(sem.contains("新标题"), "Text update missing: {sem}");
    assert!(
        sem.contains("新勾选"),
        "CheckBox label update missing: {sem}"
    );

    let tabs_id = asm
        .runtime
        .node_component_id(&s, "upd", &NodeKey::from("tabs"))
        .unwrap();
    let tab_title = tekes_ui_controls::composition::Component::children(
        asm.runtime
            .surface_host(&s, "upd")
            .unwrap()
            .get(tabs_id)
            .unwrap()
            .component::<tekes_ui_controls::composition::TabsContent>()
            .unwrap(),
    )[0]
    .component::<TextContent>()
    .unwrap()
    .text();
    assert_eq!(tab_title, "标签改名");

    let div_id = asm
        .runtime
        .node_component_id(&s, "upd", &NodeKey::from("div"))
        .unwrap();
    let div_axis = asm
        .runtime
        .surface_host(&s, "upd")
        .unwrap()
        .get(div_id)
        .unwrap()
        .component::<tekes_ui_controls::composition::SeparatorContent>()
        .unwrap()
        .axis();
    assert_eq!(div_axis, tekes_ui_controls::extended::Axis::Vertical);

    let hd_id = asm
        .runtime
        .node_component_id(&s, "upd", &NodeKey::from("hd"))
        .unwrap();
    let hd_role = asm
        .runtime
        .surface_host(&s, "upd")
        .unwrap()
        .get(hd_id)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .role();
    assert_eq!(hd_role, proposal::TextRole::DocH2);

    let tf_id = asm
        .runtime
        .node_component_id(&s, "upd", &NodeKey::from("tf"))
        .unwrap();
    let is_multi = asm
        .runtime
        .surface_host(&s, "upd")
        .unwrap()
        .get(tf_id)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .is_multiline();
    assert!(
        is_multi,
        "TextField variant update to longText must rebuild multiline surface"
    );

    let sld_id = asm
        .runtime
        .node_component_id(&s, "upd", &NodeKey::from("sld"))
        .unwrap();
    let sld_max = *asm
        .runtime
        .surface_host(&s, "upd")
        .unwrap()
        .value_range(sld_id)
        .unwrap()
        .end();
    assert!(
        (sld_max - 20.0).abs() < 1e-6,
        "Slider max must rebuild to 20.0, got {sld_max}"
    );
}

struct CheckCaptions {
    captions: Vec<(String, Rect)>,
    host: CpuTextHost,
}

impl ButtonTextRenderer for CheckCaptions {
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        self.host.measure(text, role, max_width)
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        frame: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        if role == proposal::TextRole::UiCaption && matches!(text, "First" | "Second") {
            self.captions.push((text.to_owned(), frame));
        }
    }

    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(&mut self.host)
    }
}

#[test]
fn input_checks_paint_only_the_first_error_without_replacing_focused_controls() {
    for mut field in [
        json!({"component":"TextField","variant":"number","label":"Count","value":"3"}),
        json!({"component":"Slider","value":4,"max":10}),
        json!({"component":"CheckBox","label":"Agree","value":false}),
        json!({"component":"ChoicePicker","label":"Pick","variant":"mutuallyExclusive","filterable":true,
            "options":[{"label":"Alpha","value":"a"},{"label":"Beta","value":"b"}],"value":["a"]}),
        json!({"component":"ChoicePicker","label":"Pick","variant":"multipleSelection","filterable":true,
            "options":[{"label":"Alpha","value":"a"},{"label":"Beta","value":"b"}],"value":["a"]}),
    ] {
        field["id"] = json!("field");
        let picker = field["component"] == "ChoicePicker";
        let number = field["component"] == "TextField";
        if picker {
            field["@accessibility"] = json!({"description":"Existing help"});
        }
        let mut asm = assemble_basic_core_v1(
            A2uiConfig::default(),
            ResourceQuota::default(),
            default_ports(),
        )
        .unwrap();
        let session = SessionId::from("checks");
        let out = send_json(
            &mut asm,
            &session,
            json!({"version":A2UI_PROTOCOL_VERSION,"createSurface":{
                "surfaceId":"s","catalogId":BASIC_CORE_V1_CATALOG_ID,"dataModel":{"one":false,"two":false},
                "components":[{"id":"root","component":"Column","children":["field"]},field]
            }}),
        );
        assert!(out.is_empty(), "{field} {out:?}");
        render_all_themes(&mut asm.runtime, &session, "s");
        let id = asm
            .runtime
            .node_component_id(&session, "s", &NodeKey::from("field"))
            .unwrap();
        let host = asm.runtime.surface_host(&session, "s").unwrap();
        let mount = host.get(id).unwrap().mount_identity();
        let focus = if picker {
            host.semantics()
                .into_iter()
                .find(|n| n.semantics.name.contains("筛选"))
                .unwrap()
                .id
        } else {
            id
        };
        asm.runtime
            .surface_host_mut(&session, "s")
            .unwrap()
            .focus(Some(focus), true);
        if picker || number {
            let _ = asm.adapter.dispatch_event_json(
                &mut asm.runtime,
                &session,
                "s",
                &ContentEvent::Commit {
                    text: if picker { "Beta" } else { "7" }.to_owned(),
                    replacement: number.then_some(0..1),
                },
            );
        }
        render_all_themes(&mut asm.runtime, &session, "s");
        let host = asm.runtime.surface_host(&session, "s").unwrap();
        let initial = host.get(id).unwrap().frame();
        let hits = host.pointer_regions();
        assert!(!hits.is_empty(), "{field}");
        let mut checked = field.clone();
        checked["@checks"] = json!([
            {"condition":{"@path":"/one"},"message":"First"},
            {"condition":{"@path":"/two"},"message":"Second"}
        ]);
        let update = |node: &Value| json!({"version":A2UI_PROTOCOL_VERSION,"updateComponents":{"surfaceId":"s","components":[node]}});
        let set = |path: &str, value: bool| json!({"version":A2UI_PROTOCOL_VERSION,"updateDataModel":{"surfaceId":"s","path":path,"value":value}});
        for (msg, expected) in [
            (update(&checked), Some("First")),
            (set("/one", true), Some("Second")),
            (set("/two", true), None),
            (set("/one", false), Some("First")),
            (update(&field), None),
        ] {
            let out = send_json(&mut asm, &session, msg);
            assert!(out.is_empty(), "{field} {out:?}");
            for theme in Theme::ALL {
                let mut text = CheckCaptions {
                    host: CpuTextHost,
                    captions: vec![],
                };
                let bounds = Rect::new(0., 0., 640., 480.);
                asm.runtime
                    .render_surface(
                        &session,
                        "s",
                        &mut Scene::default(),
                        &mut text,
                        bounds,
                        bounds,
                        Palette::from(theme),
                    )
                    .unwrap();
                let host = asm.runtime.surface_host(&session, "s").unwrap();
                let content = host.get(id).unwrap();
                assert_eq!(content.mount_identity(), mount, "{field}");
                assert_eq!(host.focused(), Some(focus), "{field}");
                if picker || number {
                    assert_eq!(
                        host.focused_text().unwrap().text(),
                        if picker { "Beta" } else { "7" }
                    );
                }
                assert_eq!(host.pointer_regions(), hits, "{field}");
                let sem = host
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == id)
                    .unwrap()
                    .semantics;
                assert_eq!(sem.invalid, expected.is_some(), "{field}");
                let desc = sem.description.as_deref().unwrap_or_default();
                if picker {
                    assert!(desc.contains("Existing help"));
                }
                for error in ["First", "Second"] {
                    assert_eq!(desc.contains(error), expected == Some(error), "{field}");
                }
                assert_eq!(
                    text.captions.len(),
                    usize::from(expected.is_some()),
                    "{field}"
                );
                if let Some(error) = expected {
                    let (message, rect) = &text.captions[0];
                    assert_eq!(message, error);
                    assert!(
                        rect.min_y() >= initial.max_y() && rect.max_y() <= content.frame().max_y(),
                        "{field} {rect:?} {initial:?} {:?}",
                        content.frame()
                    );
                    assert!(
                        hits.iter().all(|hit| hit.intersection(rect).is_none()),
                        "{field}"
                    );
                    for event in [
                        ContentEvent::PointerDown(rect.center()),
                        ContentEvent::PointerUp(rect.center()),
                    ] {
                        let _ = asm.adapter.dispatch_event_json(
                            &mut asm.runtime,
                            &session,
                            "s",
                            &event,
                        );
                        let host = asm.runtime.surface_host(&session, "s").unwrap();
                        assert_eq!(host.pointer_capture(), None, "{field}");
                        assert_eq!(host.focused(), Some(focus), "{field}");
                        let current = host
                            .semantics()
                            .into_iter()
                            .find(|n| n.id == id)
                            .unwrap()
                            .semantics;
                        assert_eq!(current.value, sem.value, "{field}");
                    }
                } else {
                    assert_eq!(content.frame(), initial, "{field}");
                }
            }
        }
    }
}

#[test]
fn decorated_checkbox_clicks_bind_only_inside_original_control() {
    let mut asm = assemble_basic_core_v1(
        A2uiConfig::default(),
        ResourceQuota::default(),
        default_ports(),
    )
    .unwrap();
    let session = SessionId::from("checkbox-pointer");
    let out = send_json(
        &mut asm,
        &session,
        json!({
            "version":A2UI_PROTOCOL_VERSION, "createSurface":{
                "surfaceId":"s", "catalogId":BASIC_CORE_V1_CATALOG_ID,
                "sendDataModel":true,"dataModel":{"agree":false,"valid":false},
                "components":[{"id":"root","component":"Column","children":["cb"]},
                    {"id":"cb","component":"CheckBox","label":"Agree","value":{"@path":"/agree"},
                     "@accessibility":{"description":"Existing help"},
                     "@checks":[{"condition":{"@path":"/valid"},"message":"First"}]}]
            }
        }),
    );
    assert!(out.is_empty(), "{out:?}");
    let id = asm
        .runtime
        .node_component_id(&session, "s", &NodeKey::from("cb"))
        .unwrap();
    let bounds = Rect::new(0., 0., 640., 480.);
    let mut text = CheckCaptions {
        host: CpuTextHost,
        captions: vec![],
    };
    asm.runtime
        .render_surface(
            &session,
            "s",
            &mut Scene::default(),
            &mut text,
            bounds,
            bounds,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
    let host = asm.runtime.surface_host(&session, "s").unwrap();
    let mount = host.get(id).unwrap().mount_identity();
    let hit = host.pointer_regions()[0].center();
    let caption = text.captions[0].1.center();
    let semantics = host
        .semantics()
        .into_iter()
        .find(|n| n.id == id)
        .unwrap()
        .semantics;
    let description = semantics.description.unwrap();
    assert!(description.contains("Existing help") && description.contains("First"));
    for (point, expected_capture, expected_value) in [
        (caption, None, false),
        (hit, Some((id, mount)), true),
        (caption, None, true),
    ] {
        let _ = asm.adapter.dispatch_event_json(
            &mut asm.runtime,
            &session,
            "s",
            &ContentEvent::PointerDown(point),
        );
        let host = asm.runtime.surface_host(&session, "s").unwrap();
        assert_eq!(host.pointer_capture(), expected_capture);
        let _ = asm.adapter.dispatch_event_json(
            &mut asm.runtime,
            &session,
            "s",
            &ContentEvent::PointerUp(point),
        );
        let data = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
        assert_eq!(data["surfaces"]["s"]["agree"], json!(expected_value));
        render_all_themes(&mut asm.runtime, &session, "s");
        let host = asm.runtime.surface_host(&session, "s").unwrap();
        assert_eq!(host.get(id).unwrap().mount_identity(), mount);
        if expected_capture.is_some() {
            assert_eq!(host.focused(), Some(id));
        }
    }
}
