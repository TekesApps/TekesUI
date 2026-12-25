//! Cross-message checks for the §11 examples. Full JSON Schema validation runs separately.
use anyhow::{Context, ensure};
use serde_json::{Value, json};
use tekes_ui_a2ui::{A2UI_PROTOCOL_VERSION, OFFICIAL_BASIC_CATALOG_ID};

use crate::fixtures::{OPS_CATALOG_ID, OPS_SURFACE_ID, TICKET_SURFACE_ID};

pub(super) fn check(frames: &[Value]) -> anyhow::Result<()> {
    const IN: &str = "agent_to_renderer.json";
    const OUT: &str = "renderer_to_agent.json";
    let steps = [
        ("A", "renderer_capabilities.json", "1.0"),
        ("A", "agent_capabilities.json", "1.0"),
        ("A", IN, "createSurface"),
        ("A", IN, "updateDataModel"),
        ("A", OUT, "action"),
        ("A", "renderer_data_model.json", "surfaces"),
        ("A", IN, "deleteSurface"),
        ("B", OUT, "callAgentFunction"),
        ("B", IN, "agentFunctionResponse"),
        ("B", IN, "callRendererFunction"),
        ("B", OUT, "rendererFunctionResponse"),
        ("B", IN, "callRendererFunction"),
        ("B", OUT, "rendererFunctionResponse"),
        ("C", IN, "createSurface"),
        ("C", OUT, "error"),
        ("C", OUT, "error"),
    ];
    ensure!(frames.len() == steps.len(), "expected 16 §11 records");
    for (i, (frame, (flow, schema, key))) in frames.iter().zip(steps).enumerate() {
        let payload = &frame["payload"];
        ensure!(
            frame["flow"] == flow
                && frame["schema"] == schema
                && payload[key].is_object()
                && (key == "1.0" || payload["version"] == A2UI_PROTOCOL_VERSION),
            "§11 record {} must be {flow} / {schema} / {key}",
            i + 1
        );
    }
    let body = |i: usize| &frames[i]["payload"][steps[i].2];
    for caps in [body(0), body(1)] {
        ensure!(caps["supportedCatalogIds"] == json!([OFFICIAL_BASIC_CATALOG_ID]));
    }
    ensure!(body(1)["acceptsInlineCatalogs"] == false);
    let (form, patch, action) = (body(2), body(3), body(4));
    for msg in [form, patch, action, body(6)] {
        ensure!(msg["surfaceId"] == TICKET_SURFACE_ID);
    }
    ensure!(form["catalogId"] == OFFICIAL_BASIC_CATALOG_ID && form["sendDataModel"] == true);
    ensure!(
        form["dataModel"]["ticket"] == json!({"summary":"","priority":["normal"],"urgent":false})
    );
    for id in ["summary_input", "submit_btn"] {
        let check = &component(form, id)?["@checks"][0]["condition"];
        ensure!(
            check["@call"] == "required" && check["args"]["value"]["@path"] == "/ticket/summary"
        );
    }
    let event = &component(form, "submit_btn")?["action"]["event"];
    ensure!(patch["path"] == "/ticket/priority" && patch["value"] == json!(["high"]));
    ensure!(
        action["sourceComponentId"] == "submit_btn"
            && action["name"] == "submitTicket"
            && event["name"] == action["name"]
    );
    let ticket = &body(5)[TICKET_SURFACE_ID]["ticket"];
    ensure!(
        ticket["priority"] == patch["value"]
            && ticket["urgent"] == true
            && ticket["summary"] == "滚动锚点异常"
            && action["context"] == *ticket
    );

    // Basic formatNumber is renderer-only. The ops function allows both callers.
    for (i, name, catalog) in [
        (7, "verifyAsset", OPS_CATALOG_ID),
        (9, "openUrl", OFFICIAL_BASIC_CATALOG_ID),
        (11, "formatMetric", OPS_CATALOG_ID),
    ] {
        let (call, response) = (body(i), body(i + 1));
        ensure!(
            call["callFunction"]["@call"] == name && call["callFunction"]["catalogId"] == catalog
        );
        ensure!(
            call["functionCallId"].is_string()
                && call["functionCallId"] == response["functionCallId"]
        );
        ensure!(response.get("error").is_some() != response.get("value").is_some());
    }
    ensure!(body(8)["value"]["exists"] == true);
    ensure!(body(10)["error"]["code"] == "INVALID_FUNCTION_CALL");
    ensure!(body(12)["value"] == "1,234.50");

    let board = body(13);
    ensure!(
        board["catalogId"] == OFFICIAL_BASIC_CATALOG_ID && board["surfaceId"] == OPS_SURFACE_ID
    );
    let badge = component(board, "status_badge")?;
    ensure!(badge["@catalogId"] == OPS_CATALOG_ID && badge["component"] == "OpsStatusBadge");
    let list = component(board, "task_list")?;
    ensure!(
        list["component"] == "List"
            && list["children"] == json!({"componentId":"task_row_tpl","path":"/items"})
    );
    ensure!(component(board, "task_row_tpl")?["children"] == json!(["task_idx", "task_title"]));
    ensure!(
        component(board, "task_idx")?["text"]
            == json!({"@call":"formatString","args":{"value":"#${@index(offset: 1)}"}})
    );
    ensure!(component(board, "task_title")?["text"]["@path"] == "title");
    for error in [body(14), body(15)] {
        ensure!(error["surfaceId"] == OPS_SURFACE_ID && error.get("functionCallId").is_none());
    }
    ensure!(body(14)["code"] == "VALIDATION_FAILED" && body(14)["path"] == "/components/1/text");
    ensure!(body(15)["code"] == "INTEGRITY_ERROR");
    Ok(())
}

fn component<'a>(surface: &'a Value, id: &str) -> anyhow::Result<&'a Value> {
    surface["components"]
        .as_array()
        .context("expected components")?
        .iter()
        .find(|node| node["id"] == id)
        .with_context(|| format!("missing §11 component {id}"))
}
