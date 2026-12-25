//! Project each example from the same definitions that the Gallery mounts.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use tekes_ui_a2ui::{BASIC_CORE_V2_CATALOG_ID, BASIC_CORE_V3_CATALOG_ID};

// Absolute bindings address the surface. Relative paths (e.g. "title" in
// task_row_tpl) are evaluated against the item supplied by the List template.
fn collect_data(node: &Value, model: &Value, data: &mut Value) {
    match node {
        Value::Object(fields) => {
            for (key, value) in fields {
                if matches!(key.as_str(), "@path" | "path")
                    && let Some(path) = value.as_str().and_then(|s| s.strip_prefix('/'))
                {
                    let name = path.split('/').next().unwrap();
                    data[name] = model[name].clone();
                } else {
                    collect_data(value, model, data);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_data(item, model, data);
            }
        }
        _ => {}
    }
}

pub(super) fn standalone(surface: &Value, index: usize) -> Value {
    let create = &surface["createSurface"];
    let components = create["components"].as_array().unwrap();
    let definitions: BTreeMap<_, _> = components
        .iter()
        .map(|node| (node["id"].as_str().unwrap(), node))
        .collect();

    let mut root = super::case_root(index);
    root["children"]
        .as_array_mut()
        .unwrap()
        .retain(|id| id.as_str().is_some_and(|s| s.ends_with("_card")));
    let mut pending = vec![root["children"][0].as_str().unwrap()];
    if pending[0] == "list_card" {
        // complete_task replaces list_col without resending the empty state.
        pending.extend(["empty_title", "empty_list"]);
    }
    let mut ids = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !ids.insert(id) {
            continue;
        }
        let node = definitions[id];
        pending.extend(node["child"].as_str());
        if let Some(children) = node["children"].as_array() {
            pending.extend(children.iter().filter_map(Value::as_str));
        } else {
            pending.extend(node["children"]["componentId"].as_str());
        }
    }

    let catalog_id = if ids.contains("room_card") {
        BASIC_CORE_V3_CATALOG_ID
    } else {
        BASIC_CORE_V2_CATALOG_ID
    };
    let mut data = json!({});
    let mut nodes = vec![&root];
    for node in components {
        if ids.contains(node["id"].as_str().unwrap()) {
            collect_data(node, &create["dataModel"], &mut data);
            nodes.push(node);
        }
    }
    json!({
        "version": surface["version"],
        "createSurface": {
            "surfaceId": create["surfaceId"],
            "catalogId": catalog_id,
            "sendDataModel": create["sendDataModel"],
            "dataModel": data,
            "components": nodes
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::{AppHostA2ui, OPS_CATALOG_ID, SURFACE_ID, assemble_gallery_a2ui};
    use serde_json::{Value, json};
    use tekes_ui_a2ui::{
        A2UI_PROTOCOL_VERSION, BASIC_CORE_V1_CATALOG_ID, BASIC_CORE_V2_CATALOG_ID,
        BASIC_CORE_V3_CATALOG_ID,
    };
    use tekes_ui_dynamic::{NodeKey, SessionId};

    #[test]
    fn gallery_a2ui_standalone_messages_replay_in_fresh_assemblies() {
        let ui = AppHostA2ui::new().unwrap();
        let expected: [(&str, &[&str]); 6] = [
            ("form_card", &["ticket"]),
            ("layout_card", &["problem", "plan"]),
            ("room_card", &["room"]),
            ("stock_card", &["stock"]),
            ("expense_card", &["expense"]),
            ("list_card", &["items", "emptyItems", "emptyNotice"]),
        ];
        assert_eq!(ui.initial_messages.len(), expected.len() + 1);
        for (index, messages) in ui.initial_messages.iter().enumerate() {
            let case = expected.get(index).copied();
            assert_eq!(messages.len(), if case.is_some() { 1 } else { 2 });
            for message in messages {
                let mut assembly = assemble_gallery_a2ui().unwrap();
                let session = SessionId::from("standalone-replay");
                let create = &message["createSurface"];
                let surface_id = create["surfaceId"].as_str().unwrap();
                assert_eq!(message["version"], A2UI_PROTOCOL_VERSION);
                let output = assembly.adapter.process_json(
                    &mut assembly.runtime,
                    &session,
                    &message.to_string(),
                );
                let host = assembly.runtime.surface_host(&session, surface_id);
                let Some((card, keys)) = case else {
                    assert_eq!(create["catalogId"], BASIC_CORE_V1_CATALOG_ID);
                    assert!(host.is_none(), "unexpected mount: {surface_id}");
                    assert_eq!(output.len(), 1, "{output:?}");
                    let receipt: Value = serde_json::from_str(&output[0]).unwrap();
                    assert!(receipt["error"]["code"].is_string(), "{receipt}");
                    continue;
                };
                assert!(output.is_empty(), "{card}: {output:?}");
                assert_eq!(surface_id, SURFACE_ID);
                let expected_catalog = if card == "room_card" {
                    BASIC_CORE_V3_CATALOG_ID
                } else {
                    BASIC_CORE_V2_CATALOG_ID
                };
                assert_eq!(create["catalogId"], expected_catalog);
                let model = create["dataModel"].as_object().unwrap();
                assert_eq!(model.len(), keys.len(), "{card}: {model:?}");
                assert!(keys.iter().all(|&key| model.contains_key(key)));
                let nodes = create["components"].as_array().unwrap();
                let find = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap();
                assert_eq!(find("root")["children"], json!([card]));
                for node in nodes {
                    assert_ne!(node["component"], "GalleryCaseTable");
                    let id = node["id"].as_str().unwrap();
                    assert!(!matches!(id, "intro" | "scope_caption" | "case_table"));
                    assert!(!id.ends_with("_card") || id == card);
                }
                let id = assembly
                    .runtime
                    .node_component_id(&session, surface_id, &NodeKey::from(card))
                    .unwrap();
                assert!(host.unwrap().get(id).is_some(), "{card} not mounted");
                if card == "list_card" {
                    assert_eq!(find("status_badge")["@catalogId"], OPS_CATALOG_ID);
                    assert_eq!(find("task_list")["children"]["componentId"], "task_row_tpl");
                    assert_eq!(find("empty_list")["children"]["componentId"], "empty_tpl");
                    assert_eq!(find("empty_tpl")["text"]["@path"], "title");
                    assert_eq!(find("empty_title")["text"]["@path"], "/emptyNotice");
                }
            }
        }
    }
}
