//! Offline schema inputs, in replay order. No partial export on a failed exchange.
use anyhow::ensure;
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiConfig, BASIC_CORE_V1_CATALOG_ID, IconPathCatalog, basic_core_v1_catalog_definition,
    basic_core_v2_catalog_definition, basic_core_v3_catalog_definition, media_catalog_definition,
    secure_input_catalog_definition,
};
use tekes_ui_a2ui_consumer::fixtures::{
    OPS_CATALOG_ID, RPC_SURFACE_ID, TICKET_SURFACE_ID, assemble_consumer, default_strict_config,
    flow_a_delete_json, flow_a_ticket_create_json, flow_a_update_priority_json,
    flow_b_call_renderer_bad_open_url, flow_b_call_renderer_format_number,
    flow_b_call_renderer_ops_format_metric, flow_b_create_json, flow_c_ops_board_json,
    layout_showcase_json, official_target_fixtures, ops_catalog_definition,
};
use tekes_ui_dynamic::SessionId;
use tekes_ui_icons::Glyph;

enum Reply {
    Silent,
    VerifyAsset,
    Denied,
    Formatted,
}

impl Reply {
    fn check(&self, request: &Value, output: &[String]) -> anyhow::Result<Option<Value>> {
        if matches!(self, Self::Silent) {
            ensure!(
                output.is_empty(),
                "expected no reply for {request}, got {output:?}"
            );
            return Ok(None);
        }
        ensure!(
            output.len() == 1,
            "expected one reply for {request}, got {output:?}"
        );
        let frame: Value = serde_json::from_str(&output[0])?;
        ensure!(
            frame["version"] == "1.0" && frame.as_object().is_some_and(|o| o.len() == 2),
            "unexpected renderer envelope: {frame}"
        );
        if matches!(self, Self::VerifyAsset) {
            let call = &frame["callAgentFunction"];
            ensure!(
                call["surfaceId"] == RPC_SURFACE_ID
                    && call["functionCallId"]
                        .as_str()
                        .is_some_and(|id| !id.is_empty())
                    && call["callFunction"]["@call"] == "verifyAsset"
                    && call["callFunction"]["catalogId"] == OPS_CATALOG_ID
                    && call["callFunction"]["args"]["assetId"] == "AST_42",
                "expected the reactive asset lookup, got {frame}"
            );
        } else {
            let response = &frame["rendererFunctionResponse"];
            ensure!(
                response["functionCallId"] == request["callRendererFunction"]["functionCallId"],
                "wrong request correlation: {frame}"
            );
            if matches!(self, Self::Denied) {
                ensure!(
                    response["error"]["code"] == "INVALID_FUNCTION_CALL"
                        && response.get("value").is_none(),
                    "expected permission denial, got {frame}"
                );
            } else {
                ensure!(
                    response["value"] == "1,234.50" && response.get("error").is_none(),
                    "expected successful formatMetric result, got {frame}"
                );
            }
        }
        Ok(Some(frame))
    }
}

pub(super) fn collect() -> anyhow::Result<Vec<Value>> {
    let glyph = Glyph {
        name: "host-play",
        svg: r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="currentColor" d="M 2 2 L 22 12 L 2 22 Z"/></svg>"#,
    };
    // This opt-in applies only to the host-provided glyph catalog definition.
    let icon_config = A2uiConfig {
        allow_svg_path: true,
        ..Default::default()
    };
    let mut cases = Vec::new();
    let mut emit = |schema: &str, payload: Value| {
        cases.push(json!({"schema": schema, "payload": payload}));
    };
    for catalog in [
        basic_core_v1_catalog_definition(),
        basic_core_v2_catalog_definition(),
        basic_core_v3_catalog_definition(),
        media_catalog_definition(),
        secure_input_catalog_definition(),
        ops_catalog_definition(),
        IconPathCatalog::new(&icon_config, &[glyph])?.definition(),
    ] {
        emit("catalog_definition.json", catalog);
    }

    // Schema-only inputs. Neither the layout catalog nor official Basic is
    // advertised by the strict v1 runtime below.
    emit("agent_to_renderer.json", layout_showcase_json());
    for (_, message) in official_target_fixtures() {
        emit("agent_to_renderer.json", message);
    }

    let mut assembly = assemble_consumer(default_strict_config())?;
    let session = SessionId::from("verify");
    let replay = [
        (
            flow_a_ticket_create_json(BASIC_CORE_V1_CATALOG_ID),
            Reply::Silent,
        ),
        (flow_a_update_priority_json(), Reply::Silent),
        (flow_b_create_json(), Reply::VerifyAsset),
        (flow_b_call_renderer_bad_open_url(), Reply::Denied),
        (flow_b_call_renderer_format_number(), Reply::Denied),
        (flow_b_call_renderer_ops_format_metric(), Reply::Formatted),
        (
            flow_c_ops_board_json(BASIC_CORE_V1_CATALOG_ID),
            Reply::Silent,
        ),
        (flow_a_delete_json(), Reply::Silent),
    ];
    for (i, (request, expected)) in replay.into_iter().enumerate() {
        let output =
            assembly
                .adapter
                .process_json(&mut assembly.runtime, &session, &request.to_string());
        let response = expected.check(&request, &output)?;
        let deleted = request.get("deleteSurface").is_some();
        emit("agent_to_renderer.json", request);
        if let Some(frame) = response {
            emit("renderer_to_agent.json", frame);
        }
        let model = assembly
            .adapter
            .renderer_data_model_json(&assembly.runtime, &session);
        let surfaces = &model["surfaces"];
        if deleted {
            ensure!(
                surfaces == &json!({}),
                "ticket still published after deletion: {model}"
            );
        } else {
            let priority = if i == 0 { "normal" } else { "high" };
            ensure!(
                surfaces
                    == &json!({(TICKET_SURFACE_ID): {"ticket": {
                        "priority": [priority], "summary": "", "urgent": false
                    }}}),
                "unexpected renderer model after step {}: {model}",
                i + 1
            );
        }
        emit("renderer_data_model.json", model);
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_complete_schema_matrix_and_rejects_a_denial_as_success() {
        let cases = collect().unwrap();
        assert_eq!(cases.len(), 31);
        for (schema, count) in [
            ("catalog_definition.json", 7),
            ("agent_to_renderer.json", 12),
            ("renderer_to_agent.json", 4),
            ("renderer_data_model.json", 8),
        ] {
            assert_eq!(
                cases.iter().filter(|case| case["schema"] == schema).count(),
                count
            );
        }
        let denial = cases
            .iter()
            .map(|case| &case["payload"])
            .find(|frame| frame["rendererFunctionResponse"]["functionCallId"] == "rpc_fmt_01")
            .unwrap();
        // Same request ID, but a refusal must never count as a successful response.
        assert!(
            Reply::Formatted
                .check(&flow_b_call_renderer_format_number(), &[denial.to_string()])
                .is_err()
        );
    }
}
