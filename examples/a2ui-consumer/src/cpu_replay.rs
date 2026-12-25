//! Deterministic CPU replay harness executing Flows A, B, C, official target-form separation,
//! IME/draft conflict protection, and streaming list upward scroll-anchor protection over real
//! `ContentHost` and production `tekes-ui-controls`.

mod official;

use std::rc::Rc;

use anyhow::{Context, ensure};
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, BASIC_CORE_V1_CATALOG_ID, OFFICIAL_BASIC_CATALOG_ID,
    build_renderer_capabilities,
};
use tekes_ui_controls::composition::{
    Button, ComponentId, ContentEvent, ContentReadingAnchorUpdate, ContentReadingPosition,
    ListContent, ScrollContent, StatusBadgeContent, TextContent, TextFieldContent,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ReadingDocumentVersion, TextEditCommand,
    TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{DynamicRuntime, NodeKey, SessionId};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

use crate::fixtures::{
    OPS_CATALOG_ID, OPS_SURFACE_ID, RPC_SURFACE_ID, TICKET_SURFACE_ID, assemble_consumer,
    default_strict_config, flow_a_delete_json, flow_a_ticket_create_json,
    flow_a_update_priority_json, flow_b_call_renderer_bad_open_url,
    flow_b_call_renderer_format_number, flow_b_call_renderer_ops_format_metric, flow_b_create_json,
    flow_c_ops_board_json, official_target_fixtures, official_target_frames,
};

/// Minimal deterministic CPU text host driving real `ContentHost` measure/arrange/paint.
#[derive(Debug, Default)]
pub struct CpuTextHost;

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

pub fn render_all_themes(
    runtime: &mut DynamicRuntime,
    session: &SessionId,
    surface_id: &str,
    frame: Rect,
) -> anyhow::Result<()> {
    let mut text = CpuTextHost;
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
            .map_err(|e| anyhow::anyhow!("render failed for {theme:?}: {e}"))?;
    }
    Ok(())
}

fn focus_after_layout(
    asm: &mut tekes_ui_a2ui::BasicCoreAssembly,
    session: &SessionId,
    surface_id: &str,
    node_key: &str,
) -> anyhow::Result<tekes_ui_controls::composition::ComponentId> {
    render_all_themes(
        &mut asm.runtime,
        session,
        surface_id,
        Rect::new(0.0, 0.0, 640.0, 480.0),
    )?;
    let id = asm
        .runtime
        .node_component_id(session, surface_id, &NodeKey::from(node_key))
        .with_context(|| format!("missing mounted node '{node_key}'"))?;
    let host = asm
        .runtime
        .surface_host_mut(session, surface_id)
        .context("missing surface host")?;
    ensure!(
        host.focus(Some(id), true),
        "failed to focus '{node_key}' after layout"
    );
    ensure!(
        host.focused() == Some(id),
        "focused mismatch on '{node_key}'"
    );
    Ok(id)
}

fn send_key_pair(
    asm: &mut tekes_ui_a2ui::BasicCoreAssembly,
    session: &SessionId,
    surface_id: &str,
    key: ControlKey,
) -> Vec<Value> {
    [true, false]
        .iter()
        .flat_map(|down| {
            asm.adapter.dispatch_event_json(
                &mut asm.runtime,
                session,
                surface_id,
                &ContentEvent::Key { key, down: *down },
            )
        })
        .map(|s| serde_json::from_str(&s).expect("valid outbound JSON"))
        .collect()
}

/// Flow A: exact post-layout flow aligned with `native4.rs` (subset `basic-core-v1`).
pub fn run_flow_a() -> anyhow::Result<Value> {
    let cfg = default_strict_config();
    let caps = build_renderer_capabilities(
        &cfg,
        &[
            BASIC_CORE_V1_CATALOG_ID.to_owned(),
            OPS_CATALOG_ID.to_owned(),
        ],
        &[],
        None,
    )?;
    ensure!(
        !caps
            .v1_0
            .supported_catalog_ids
            .contains(&OFFICIAL_BASIC_CATALOG_ID.to_owned()),
        "subset runtime must never advertise OFFICIAL_BASIC_CATALOG_ID"
    );
    ensure!(
        caps.v1_0
            .supported_catalog_ids
            .contains(&BASIC_CORE_V1_CATALOG_ID.to_owned())
    );

    let mut asm = assemble_consumer(cfg)?;
    let session = SessionId::from("consumer-flow-a");

    // Verify official Basic ID is rejected on this P1 subset runtime.
    let official_out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_a_ticket_create_json(OFFICIAL_BASIC_CATALOG_ID).to_string(),
    );
    ensure!(
        !official_out.is_empty(),
        "OFFICIAL_BASIC_CATALOG_ID must be rejected in P1 subset runtime"
    );
    ensure!(
        asm.runtime
            .surface_host(&session, TICKET_SURFACE_ID)
            .is_none()
    );

    // Verify obscured variant is rejected atomically and clean recovery succeeds.
    let mut bad = flow_a_ticket_create_json(BASIC_CORE_V1_CATALOG_ID);
    bad["createSurface"]["components"][1]["variant"] = json!("obscured");
    let bad_out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &bad.to_string());
    ensure!(!bad_out.is_empty(), "obscured TextField must be rejected");
    ensure!(
        asm.runtime
            .surface_host(&session, TICKET_SURFACE_ID)
            .is_none()
    );

    // Create valid Flow A ticket form.
    let out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_a_ticket_create_json(BASIC_CORE_V1_CATALOG_ID).to_string(),
    );
    ensure!(out.is_empty(), "unexpected createSurface errors: {out:?}");

    let submit_id = asm
        .runtime
        .node_component_id(&session, TICKET_SURFACE_ID, &NodeKey::from("submit_btn"))
        .context("submit_btn missing")?;
    ensure!(
        asm.runtime
            .surface_host(&session, TICKET_SURFACE_ID)
            .unwrap()
            .get(submit_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled(),
        "submit_btn must start disabled when summary is empty"
    );

    focus_after_layout(&mut asm, &session, TICKET_SURFACE_ID, "summary_input")?;
    let commit_out = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        TICKET_SURFACE_ID,
        &ContentEvent::Commit {
            text: "滚动锚点异常".to_owned(),
            replacement: None,
        },
    );
    ensure!(commit_out.is_empty(), "commit errors: {commit_out:?}");

    focus_after_layout(&mut asm, &session, TICKET_SURFACE_ID, "urgent_check")?;
    let _ = send_key_pair(&mut asm, &session, TICKET_SURFACE_ID, ControlKey::Space);

    let upd_out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_a_update_priority_json().to_string(),
    );
    ensure!(upd_out.is_empty(), "updateDataModel errors: {upd_out:?}");

    let expected = json!({
        "summary": "滚动锚点异常",
        "priority": ["high"],
        "urgent": true
    });
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    ensure!(
        dm["surfaces"][TICKET_SURFACE_ID]["ticket"] == expected,
        "data model mismatch: {dm}"
    );

    focus_after_layout(&mut asm, &session, TICKET_SURFACE_ID, "submit_btn")?;
    let events = send_key_pair(&mut asm, &session, TICKET_SURFACE_ID, ControlKey::Enter);
    ensure!(events.len() == 1, "expected 1 action frame, got {events:?}");
    let action = &events[0]["action"];
    ensure!(action["name"] == "submitTicket");
    ensure!(action["sourceComponentId"] == "submit_btn");
    ensure!(action["userMessage"] == "提交工单");
    ensure!(action["context"] == expected);
    let ts = action["timestamp"]
        .as_str()
        .context("missing action timestamp")?;
    ensure!(
        ts != "2026-01-01T00:00:00Z" && ts.ends_with('Z') && ts.len() == 20,
        "expected real UTC RFC3339 timestamp, got {ts}"
    );

    // a2uiRendererDataModel travels as session-scoped metadata alongside the action.
    ensure!(action["surfaceId"] == TICKET_SURFACE_ID);
    let metadata = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    ensure!(
        metadata
            == json!({
                "version": A2UI_PROTOCOL_VERSION,
                "surfaces": { (TICKET_SURFACE_ID): { "ticket": action["context"] } }
            }),
        "unexpected post-action renderer metadata: {metadata}"
    );
    let other = SessionId::from("consumer-flow-a-other");
    let empty_metadata = json!({"version": A2UI_PROTOCOL_VERSION, "surfaces": {}});
    ensure!(
        asm.adapter.renderer_data_model_json(&asm.runtime, &other) == empty_metadata,
        "another session must not receive the ticket"
    );
    let del_out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_a_delete_json().to_string(),
    );
    ensure!(del_out.is_empty(), "deleteSurface errors: {del_out:?}");
    ensure!(
        asm.runtime
            .surface_host(&session, TICKET_SURFACE_ID)
            .is_none()
    );

    ensure!(
        asm.adapter.renderer_data_model_json(&asm.runtime, &session) == empty_metadata,
        "deleted ticket must be retired from renderer metadata"
    );
    Ok(json!({
        "flow": "A",
        "a2uiRendererDataModel": metadata,
        "sessionIsolationVerified": true,
        "status": "passed",
        "catalogId": BASIC_CORE_V1_CATALOG_ID,
        "timestamp": ts,
        "context": action["context"]
    }))
}

/// Flow B: bidirectional RPC (`callAgentFunction` <-> `agentFunctionResponse`) +
/// `callRendererFunction` permissions (Basic renderer-only calls denied, ops formatMetric allowed).
pub fn run_flow_b() -> anyhow::Result<Value> {
    let mut asm = assemble_consumer(default_strict_config())?;
    let session = SessionId::from("consumer-flow-b");

    let out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_b_create_json().to_string(),
    );
    ensure!(
        out.len() == 1,
        "expected reactive callAgentFunction frame, got {out:?}"
    );
    let call_frame: Value = serde_json::from_str(&out[0])?;
    let call_id = call_frame["callAgentFunction"]["functionCallId"]
        .as_str()
        .context("missing functionCallId")?
        .to_owned();
    ensure!(
        call_frame["callAgentFunction"]["callFunction"]["@call"] == "verifyAsset"
            && call_frame["callAgentFunction"]["callFunction"]["catalogId"] == OPS_CATALOG_ID
    );

    let resp_msg = json!({
        "version": A2UI_PROTOCOL_VERSION,
        "agentFunctionResponse": {
            "functionCallId": call_id,
            "value": "verified:AST_42"
        }
    });
    let resolve_out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &resp_msg.to_string());
    ensure!(resolve_out.is_empty(), "resolve errors: {resolve_out:?}");

    let status_id = asm
        .runtime
        .node_component_id(&session, RPC_SURFACE_ID, &NodeKey::from("asset_status"))
        .context("asset_status missing")?;
    let rendered = asm
        .runtime
        .surface_host(&session, RPC_SURFACE_ID)
        .unwrap()
        .get(status_id)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .text()
        .to_owned();
    ensure!(
        rendered == "verified:AST_42",
        "expected bound text updated from RPC result, got '{rendered}'"
    );

    let bad_open: Value = serde_json::from_str(
        &asm.adapter.process_json(
            &mut asm.runtime,
            &session,
            &flow_b_call_renderer_bad_open_url().to_string(),
        )[0],
    )?;
    ensure!(
        bad_open["rendererFunctionResponse"]["error"]["code"] == "INVALID_FUNCTION_CALL",
        "openUrl must be rejected with INVALID_FUNCTION_CALL: {bad_open}"
    );

    // Per official catalog_definition.json, omitted allowedCallers defaults to rendererOnly;
    // Basic Catalog v1.0 formatNumber omits allowedCallers and is therefore rejected for agent calls.
    let denied_fmt: Value = serde_json::from_str(
        &asm.adapter.process_json(
            &mut asm.runtime,
            &session,
            &flow_b_call_renderer_format_number().to_string(),
        )[0],
    )?;
    ensure!(
        denied_fmt["rendererFunctionResponse"]["error"]["code"] == "INVALID_FUNCTION_CALL",
        "formatNumber (default rendererOnly) must be rejected: {denied_fmt}"
    );

    // Explicitly authorized ops/v1 rendererOrAgent function succeeds.
    let good_fmt: Value = serde_json::from_str(
        &asm.adapter.process_json(
            &mut asm.runtime,
            &session,
            &flow_b_call_renderer_ops_format_metric().to_string(),
        )[0],
    )?;
    ensure!(
        good_fmt["rendererFunctionResponse"]["value"] == "1,234.50",
        "ops/v1::formatMetric mismatch: {good_fmt}"
    );

    Ok(json!({
        "flow": "B",
        "status": "passed",
        "rpcResultText": rendered,
        "openUrlDenied": bad_open["rendererFunctionResponse"]["error"]["code"],
        "formatNumberDefaultRendererOnlyDenied": denied_fmt["rendererFunctionResponse"]["error"]["code"],
        "formatNumberResult": good_fmt["rendererFunctionResponse"]["value"]
    }))
}

/// Flow C: multi-catalog (`basic-core-v1` + `ops/v1`), `${@index(offset: 1)}`, and real error frames.
pub fn run_flow_c() -> anyhow::Result<Value> {
    let mut asm = assemble_consumer(default_strict_config())?;
    let session = SessionId::from("consumer-flow-c");

    let out = asm.adapter.process_json(
        &mut asm.runtime,
        &session,
        &flow_c_ops_board_json(BASIC_CORE_V1_CATALOG_ID).to_string(),
    );
    ensure!(out.is_empty(), "Flow C create errors: {out:?}");
    render_all_themes(
        &mut asm.runtime,
        &session,
        OPS_SURFACE_ID,
        Rect::new(0.0, 0.0, 640.0, 480.0),
    )?;

    let badge_id = asm
        .runtime
        .node_component_id(&session, OPS_SURFACE_ID, &NodeKey::from("status_badge"))
        .context("status_badge missing")?;
    let host = asm.runtime.surface_host(&session, OPS_SURFACE_ID).unwrap();
    let badge = host
        .get(badge_id)
        .unwrap()
        .component::<StatusBadgeContent>()
        .context("OpsStatusBadge must mount real StatusBadgeContent")?;
    let badge_label = badge.label().to_owned();
    ensure!(badge_label == "在线", "unexpected badge label");

    let semantics = host.semantics();
    let text_names: Vec<&str> = semantics
        .iter()
        .map(|n| n.semantics.name.as_str())
        .collect();
    ensure!(
        text_names.contains(&"#1") && text_names.contains(&"#2"),
        "expected ${{@index(offset: 1)}} rendered as #1 and #2, got {text_names:?}"
    );

    // Duplicate create -> real INTEGRITY_ERROR.
    let dup_err: Value = serde_json::from_str(
        &asm.adapter.process_json(
            &mut asm.runtime,
            &session,
            &flow_c_ops_board_json(BASIC_CORE_V1_CATALOG_ID).to_string(),
        )[0],
    )?;
    ensure!(dup_err["error"]["code"] == "INTEGRITY_ERROR");

    // Wrong Text.text type -> real VALIDATION_FAILED.
    let bad_text = json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": "bad_text_c",
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "components": [{ "id": "root", "component": "Text", "text": 99 }]
        }
    });
    let val_err: Value = serde_json::from_str(
        &asm.adapter
            .process_json(&mut asm.runtime, &session, &bad_text.to_string())[0],
    )?;
    ensure!(val_err["error"]["code"] == "VALIDATION_FAILED");

    Ok(json!({
        "flow": "C",
        "status": "passed",
        "badgeLabel": badge_label,
        "indexedLabelsFound": ["#1", "#2"],
        "integrityErrorCode": dup_err["error"]["code"],
        "validationErrorCode": val_err["error"]["code"]
    }))
}

/// IME preedit deferral, draft preservation, and streaming list upward scroll-anchor protection.
pub fn run_ime_draft_and_scroll_faults() -> anyhow::Result<Value> {
    let mut asm = assemble_consumer(default_strict_config())?;
    let session = SessionId::from("consumer-faults");
    let surf = "fault_surface";

    let log_rows = |count: usize| {
        (0..count)
            .map(|i| json!({ "title": format!("日志条目 {i:02}") }))
            .collect::<Vec<_>>()
    };
    // ScrollBox fills its constraint and its custom catalog has no weight prop.
    // Allocate the height left below the editor through a flexible Basic Column.
    let create = json!({
        "version": A2UI_PROTOCOL_VERSION,
        "createSurface": {
            "surfaceId": surf,
            "catalogId": BASIC_CORE_V1_CATALOG_ID,
            "sendDataModel": true,
            "dataModel": {
                "draft": "初始草稿",
                "items": log_rows(40)
            },
            "components": [
                { "id": "root", "component": "Column", "children": ["editor", "stream_slot"] },
                { "id": "stream_slot", "component": "Column", "weight": 1, "children": ["stream_scroll"] },
                {
                    "id": "editor",
                    "component": "TextField",
                    "label": "草稿",
                    "value": { "@path": "/draft" },
                    "variant": "shortText"
                },
                {
                    "id": "stream_scroll",
                    "component": "ScrollBox",
                    "@catalogId": OPS_CATALOG_ID,
                    "child": "stream_list"
                },
                {
                    "id": "stream_list",
                    "component": "List",
                    "direction": "vertical",
                    "children": {
                        "componentId": "log_tpl",
                        "path": "/items"
                    }
                },
                {
                    "id": "log_tpl",
                    "component": "Text",
                    "text": { "@path": "title" }
                }
            ]
        }
    });
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &create.to_string());
    ensure!(out.is_empty(), "fault surface create errors: {out:?}");

    // 1. IME preedit defers remote patch; Escape cancels composition and flushes remote text.
    let editor_id = focus_after_layout(&mut asm, &session, surf, "editor")?;
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        surf,
        &ContentEvent::Preedit {
            text: "pinyin".to_owned(),
            selection: 6..6,
            clauses: std::iter::once(0..6).collect(),
            replacement: None,
        },
    );
    let draft = |runtime: &DynamicRuntime| {
        runtime
            .draft_state(&session, surf, editor_id)
            .expect("bound editor draft")
            .journal()
            .clone()
    };
    ensure!(
        asm.runtime
            .surface_host(&session, surf)
            .unwrap()
            .is_composing()
    );
    ensure!(draft(&asm.runtime).current().payload == "初始草稿");
    let remote_during_ime = json!({
        "version": A2UI_PROTOCOL_VERSION,
        "updateDataModel": {
            "surfaceId": surf,
            "path": "/draft",
            "value": "远端更新A"
        }
    });
    ensure!(
        asm.adapter
            .process_json(&mut asm.runtime, &session, &remote_during_ime.to_string())
            .is_empty()
    );
    ensure!(
        asm.runtime
            .surface_host(&session, surf)
            .unwrap()
            .get(editor_id)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text()
            != "远端更新A",
        "remote update must be deferred while IME is composing"
    );
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        surf,
        &ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        },
    );
    ensure!(
        asm.runtime
            .surface_host(&session, surf)
            .unwrap()
            .get(editor_id)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text()
            == "远端更新A",
        "Escape cancel must flush pending remote patch"
    );

    ensure!(
        !asm.runtime
            .surface_host(&session, surf)
            .unwrap()
            .is_composing()
    );
    ensure!(draft(&asm.runtime).current().payload == "远端更新A");

    // 2. The consumer owns submission and acknowledgement. Follow the live editor
    // revisions while a submission of the first local edit is in flight.
    let _ = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        surf,
        &ContentEvent::Commit {
            text: "本地补充".to_owned(),
            replacement: None,
        },
    );
    let local_text = asm
        .runtime
        .surface_host(&session, surf)
        .unwrap()
        .get(editor_id)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .text()
        .to_owned();
    let dm = asm.adapter.renderer_data_model_json(&asm.runtime, &session);
    ensure!(dm["surfaces"][surf]["draft"] == local_text);

    ensure!(local_text.contains("本地补充"));
    let mut submissions = draft(&asm.runtime);
    let sent = submissions.begin_submission("draft-request-1", |_| Ok(()))?;
    ensure!(sent.draft.payload == local_text);
    let newer = format!("{local_text}，继续编辑");
    let out = asm.adapter.dispatch_event_json(
        &mut asm.runtime,
        &session,
        surf,
        &ContentEvent::Commit {
            text: newer.clone(),
            replacement: Some(0..local_text.encode_utf16().count()),
        },
    );
    ensure!(out.is_empty(), "second edit failed: {out:?}");
    let latest = draft(&asm.runtime);
    ensure!(latest.current().payload == newer && latest.current().version > sent.draft.version);
    submissions.edit(latest.current().payload.clone(), |_| Ok(()))?;
    ensure!(submissions.current() == latest.current());
    ensure!(submissions.acknowledge(
        &sent.draft.identity,
        sent.draft.version,
        &sent.request_id,
        |_| Ok(())
    )?);
    ensure!(
        submissions.acknowledged() == Some(sent.draft.version)
            && !submissions.is_acknowledged()
            && submissions.current() == latest.current(),
        "late confirmation changed the newer editor revision"
    );
    ensure!(
        asm.adapter.renderer_data_model_json(&asm.runtime, &session)["surfaces"][surf]["draft"]
            == newer
    );

    // A controlled update preserves the local undo stack. Undo must recover the
    // preceding local edit, then Redo must restore the actual remote value.
    let mut patch = remote_during_ime;
    patch["updateDataModel"]["value"] = json!("远端更新B");
    let out = asm
        .adapter
        .process_json(&mut asm.runtime, &session, &patch.to_string());
    ensure!(out.is_empty(), "controlled update failed: {out:?}");
    ensure!(draft(&asm.runtime).current().payload == "远端更新B");
    for (command, expected_text) in [
        (TextEditCommand::Undo, local_text.as_str()),
        (TextEditCommand::Redo, "远端更新B"),
    ] {
        let previous = draft(&asm.runtime).current().version;
        let out = asm.adapter.dispatch_event_json(
            &mut asm.runtime,
            &session,
            surf,
            &ContentEvent::TextCommand(command),
        );
        ensure!(out.is_empty(), "undo/redo failed: {out:?}");
        let journal = draft(&asm.runtime);
        ensure!(
            journal.current().version > previous && journal.current().payload == expected_text,
            "unexpected undo/redo revision: {:?}",
            journal.current()
        );
        let host = asm.runtime.surface_host(&session, surf).unwrap();
        ensure!(host.text_surface(editor_id).unwrap().text() == expected_text);
        ensure!(
            asm.adapter.renderer_data_model_json(&asm.runtime, &session)["surfaces"][surf]["draft"]
                == expected_text
        );
    }

    // 3. Streaming list upward reading scroll anchor + explicit return-to-latest.
    let scroll_id = asm
        .runtime
        .node_component_id(&session, surf, &NodeKey::from("stream_scroll"))
        .context("stream_scroll missing")?;
    let list_id = asm
        .runtime
        .node_component_id(&session, surf, &NodeKey::from("stream_list"))
        .context("stream_list missing")?;
    let viewport = Rect::new(0.0, 0.0, 480.0, 220.0);
    let render = |rt: &mut DynamicRuntime| {
        rt.render_surface(
            &session,
            surf,
            &mut Scene::default(),
            &mut CpuTextHost,
            viewport,
            viewport,
            Palette::from(Theme::LIGHT),
        )
        .map_err(|e| anyhow::anyhow!("scroll layout: {e}"))
    };
    // Titles are unique, immutable log keys in this fixture. Bind them to the
    // actual mounted template rows instead of inferring ids from list indices.
    let keys = |rt: &DynamicRuntime| -> anyhow::Result<Vec<(String, ComponentId)>> {
        rt.surface_host(&session, surf)
            .and_then(|h| h.get(list_id))
            .and_then(|c| c.component::<ListContent>())
            .context("stream list not mounted")?
            .items()
            .iter()
            .map(|row| {
                let title = row
                    .component::<TextContent>()
                    .context("expected log text")?
                    .text();
                Ok((title.to_owned(), row.id()))
            })
            .collect()
    };
    let before = keys(&asm.runtime)?;
    ensure!(before.len() == 40);
    let (version, ()) = asm
        .runtime
        .surface_host_mut(&session, surf)
        .unwrap()
        .set_scroll_reading_document(
            scroll_id,
            "stream",
            1,
            before.iter().map(|row| row.1).collect(),
            |_| (),
        )
        .map_err(|e| anyhow::anyhow!("attach stream: {e:?}"))?;
    render(&mut asm.runtime)?;
    let limit_before = {
        let sc = asm
            .runtime
            .surface_host_mut(&session, surf)
            .unwrap()
            .get_mut(scroll_id)
            .unwrap()
            .component_mut::<ScrollContent>()
            .unwrap();
        let limit = sc.scroll().limit().y;
        ensure!(
            limit > 20.0,
            "expected scrollable overflow, got limit={limit}"
        );
        ensure!(sc.follow_latest() && sc.is_following_latest());
        sc.stop_following();
        ensure!(sc.scroll_to(0.0, limit * 0.4));
        limit
    };
    render(&mut asm.runtime)?;
    struct History {
        item: String,
        id: ComponentId,
        mount: u64,
        top: f32,
        within: f32,
        screen_y: f32,
        offset: f32,
        limit: f32,
    }
    let history = |rt: &DynamicRuntime,
                   version: &ReadingDocumentVersion,
                   rows: &[(String, ComponentId)]|
     -> anyhow::Result<_> {
        let host = rt.surface_host(&session, surf).unwrap();
        let sc = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        ensure!(!sc.is_following_latest());
        let checkpoint = host
            .capture_scroll_reading_checkpoint(scroll_id, version, rows)
            .map_err(|e| anyhow::anyhow!("history checkpoint: {e:?}"))?;
        let ContentReadingPosition::History {
            item,
            within,
            screen_y,
            ..
        } = checkpoint.position
        else {
            anyhow::bail!("stream unexpectedly followed latest")
        };
        let id = rows
            .iter()
            .find(|row| row.0 == item)
            .context("missing anchor key")?
            .1;
        let row = host.get(id).context("missing anchor row")?;
        ensure!(
            row.visible().is_some(),
            "history anchor is outside the viewport"
        );
        Ok(History {
            item,
            id,
            mount: row.mount_identity(),
            top: row.frame().min_y(),
            within,
            screen_y,
            offset: sc.scroll().offset.y,
            limit: sc.scroll().limit().y,
        })
    };
    let prior = history(&asm.runtime, &version, &before)?;
    ensure!(prior.offset > 0.0 && prior.offset < limit_before);
    let append = |asm: &mut tekes_ui_a2ui::BasicCoreAssembly,
                  version: &ReadingDocumentVersion,
                  count: usize|
     -> anyhow::Result<_> {
        let message = json!({"version":A2UI_PROTOCOL_VERSION,"updateDataModel":{
            "surfaceId":surf,"path":"/items","value":log_rows(count)
        }});
        let out = asm
            .adapter
            .process_json(&mut asm.runtime, &session, &message.to_string());
        ensure!(out.is_empty(), "stream append: {out:?}");
        let rows = keys(&asm.runtime)?;
        ensure!(rows.len() == count);
        let (next, ()) = asm
            .runtime
            .surface_host_mut(&session, surf)
            .unwrap()
            .update_scroll_reading_document(
                scroll_id,
                version,
                version.revision() + 1,
                rows.iter().map(|row| row.1).collect(),
                |_| (),
            )
            .map_err(|e| anyhow::anyhow!("advance stream: {e:?}"))?;
        render(&mut asm.runtime)?;
        Ok((next, rows))
    };
    let (next, after) = append(&mut asm, &version, 50)?;
    ensure!(
        after.starts_with(&before),
        "existing rows changed during append"
    );
    let current = history(&asm.runtime, &next, &after)?;
    ensure!(
        current.item == prior.item && current.id == prior.id && current.mount == prior.mount,
        "history anchor remounted or changed"
    );
    ensure!(
        (current.top - prior.top).abs() < 0.001
            && (current.within - prior.within).abs() < 0.001
            && (current.screen_y - prior.screen_y).abs() < 0.001,
        "history anchor moved on append"
    );
    ensure!((current.offset - prior.offset).abs() < 0.001 && current.limit > prior.limit);
    let sc = asm
        .runtime
        .surface_host_mut(&session, surf)
        .unwrap()
        .get_mut(scroll_id)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap();
    ensure!(
        sc.follow_latest(),
        "explicit follow_latest was not accepted"
    );
    render(&mut asm.runtime)?;
    let latest = |rt: &DynamicRuntime,
                  version: &ReadingDocumentVersion,
                  rows: &[(String, ComponentId)]|
     -> anyhow::Result<_> {
        let host = rt.surface_host(&session, surf).unwrap();
        let sc = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        let checkpoint = host
            .capture_scroll_reading_checkpoint(scroll_id, version, rows)
            .map_err(|e| anyhow::anyhow!("latest checkpoint: {e:?}"))?;
        ensure!(
            sc.is_following_latest()
                && checkpoint.position == ContentReadingPosition::FollowingLatest
        );
        ensure!(
            sc.reading_result()
                .is_some_and(|r| r.anchor == ContentReadingAnchorUpdate::FollowingLatest)
        );
        let offset = sc.scroll().offset.y;
        let limit = sc.scroll().limit().y;
        ensure!(
            (offset - limit).abs() < 0.001,
            "following offset {offset} vs limit {limit}"
        );
        let tail = rows.last().context("stream is empty")?.1;
        let row = host.get(tail).context("missing latest row")?;
        let owner = host.get(scroll_id).context("missing scroll owner")?;
        let list = host.get(list_id).context("missing stream list")?;
        let visible = row
            .visible()
            .and_then(|r| r.intersection(&owner.visible()?))
            .and_then(|r| r.intersection(&viewport));
        ensure!(
            visible.is_some_and(|r| r.size.width > 0.0
                && (r.size.height - row.frame().size.height).abs() < 0.001
                && r.size.height > 0.0),
            "latest row not fully visible: revision={} limit={limit} offset={offset} row={:?}/{:?} scroll={:?}/{:?} list={:?}/{:?} viewport={viewport:?}",
            version.revision(),
            row.frame(),
            row.visible(),
            owner.frame(),
            owner.visible(),
            list.frame(),
            list.visible()
        );
        Ok((offset, limit))
    };
    let (explicit_offset, _) = latest(&asm.runtime, &next, &after)?;
    // No second navigation command. Only the document advance and layout may
    // bring the new tail into view.
    let (final_version, final_rows) = append(&mut asm, &next, 60)?;
    ensure!(final_rows.starts_with(&after));
    let (follow_offset, follow_limit) = latest(&asm.runtime, &final_version, &final_rows)?;
    ensure!(follow_limit > current.limit && follow_offset > explicit_offset);

    Ok(json!({
        "imeDeferredAndEscapeFlushed": true,
        "localDraftProtected": true,
        "lateAcknowledgementPreservedNewerRevision": true,
        "undoRedoPreservedAcrossRemotePatch": true,
        "scrollAnchorPreservedOnTailAppend": true,
        "explicitReturnToLatestVerified": true,
        "automaticFollowVerified": true,
        "historyItem": prior.item,
        "historyScreenY": prior.screen_y,
        "historyScreenYAfterAppend": current.screen_y,
        "explicitFollowOffset": explicit_offset,
        "offsetAfterFollowAppend": follow_offset,
        "limitAfterFollowAppend": follow_limit,
        "readingOffset": prior.offset,
        "offsetAfterAppend": current.offset,
        "limitBefore": limit_before,
        "limitAfter": current.limit
    }))
}

/// Check all §11 records and exercise only the three inbound catalog rejection probes.
pub fn verify_official_target_fixtures_separate() -> anyhow::Result<Value> {
    let mut asm = assemble_consumer(default_strict_config())?;
    let session = SessionId::from("official-target-check");
    let frames = official_target_frames()?;
    official::check(&frames)?;
    let fixtures = official_target_fixtures();
    let mut rejected = Vec::new();
    for (name, msg) in &fixtures {
        let out = asm
            .adapter
            .process_json(&mut asm.runtime, &session, &msg.to_string());
        ensure!(
            out.len() == 1,
            "{name}: expected one rejection, got {out:?}"
        );
        let rejection: Value = serde_json::from_str(&out[0])?;
        if let Some(request) = msg.get("callRendererFunction") {
            let response = &rejection["rendererFunctionResponse"];
            ensure!(
                response["functionCallId"] == request["functionCallId"]
                    && response["error"]["code"] == "INVALID_FUNCTION_CALL",
                "{name}: unexpected RPC rejection {rejection}"
            );
        } else {
            let surface = msg["createSurface"]["surfaceId"]
                .as_str()
                .context("missing surface")?;
            ensure!(
                rejection["error"]["code"] == "CATALOG_NOT_FOUND"
                    && rejection["error"]["surfaceId"] == surface
                    && asm.runtime.surface_host(&session, surface).is_none(),
                "{name}: expected rejection before mounting, got {rejection}"
            );
        }
        rejected.push(name);
    }
    Ok(json!({
        "officialCatalogId": OFFICIAL_BASIC_CATALOG_ID,
        "subsetCatalogId": BASIC_CORE_V1_CATALOG_ID,
        "targetStructureChecks": {"A": 7, "B": 6, "C": 3},
        "targetFixturesRejectedBySubset": rejected
    }))
}

/// Run all pure-CPU offline checks and return a machine-readable JSON summary.
pub fn run_all_cpu_checks() -> anyhow::Result<Value> {
    let flow_a = run_flow_a()?;
    let flow_b = run_flow_b()?;
    let flow_c = run_flow_c()?;
    let faults = run_ime_draft_and_scroll_faults()?;
    let official_sep = verify_official_target_fixtures_separate()?;
    #[cfg(target_os = "macos")]
    let apphost_cpu = crate::apphost_embed::verify_apphost_local_container_cpu()?;
    #[cfg(not(target_os = "macos"))]
    let apphost_cpu = json!({ "status": "not-applicable-non-macos" });

    Ok(json!({
        "flowA": flow_a,
        "flowB": flow_b,
        "flowC": flow_c,
        "faults": faults,
        "officialTargetSeparation": official_sep,
        "appHostLocalContainerCpu": apphost_cpu,
        "gpuOffscreen": "not-run",
        "nativeWindow": "not-run",
        "physicalIme": "not-run",
        "voiceOver": "deferred-by-user"
    }))
}
