//! Validate the editor's wire messages before adding any Gallery nodes.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiJsonError, BASIC_CORE_V3_CATALOG_ID, BasicCoreAssembly, decode_envelope_json,
};
use tekes_ui_dynamic::{NodeKey, SessionId};

use super::{
    GALLERY_CHROME_NODES, SURFACE_ID, assemble_gallery_a2ui, assemble_gallery_with_limits,
    gallery_chrome,
};

const PREVIEW: &str = "gallery_preview_root";
const RESERVED: [&str; 4] = [PREVIEW, "intro", "scope_caption", "case_table"];

fn children(node: &Value) -> impl Iterator<Item = &str> {
    ["child", "trigger", "content"]
        .into_iter()
        .filter_map(move |key| node[key].as_str())
        .chain(node["children"]["componentId"].as_str())
        .chain(
            node["children"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        )
        .chain(
            node["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tab| tab["child"].as_str()),
        )
}

// The streaming adapter can retain the last mounted tree when an update
// references a future node. Don't present that stale tree as the edited result.
fn check_snapshot(messages: &[(Value, &str)]) -> Result<(), String> {
    let mut definitions = BTreeMap::new();
    for (message, op) in messages {
        for node in message[*op]["components"].as_array().into_iter().flatten() {
            if let Some(id) = node["id"].as_str() {
                definitions.insert(id, node);
            }
        }
    }
    let mut pending = vec!["root"];
    let mut visited = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if visited.insert(id) {
            let node = definitions.get(id).ok_or_else(|| {
                format!(
                    "/components 缺少组件 {}",
                    id.chars().take(64).collect::<String>()
                )
            })?;
            pending.extend(children(node));
        }
    }
    Ok(())
}

fn check_components(body: &Value, op: &str) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for (index, node) in body["components"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let path = format!("/{op}/components/{index}");
        if node["component"] == "GalleryCaseTable" {
            return Err(format!("{path}/component 不能使用 Gallery 专用表格"));
        }
        if let Some(id) = node["id"].as_str()
            && (RESERVED.contains(&id) || !ids.insert(id))
        {
            return Err(format!("{path}/id 组件编号重复或由 Gallery 保留"));
        }
        // A forward reference must not become a reference to the wrapper.
        if children(node).any(|s| RESERVED.contains(&s) || s == "root") {
            return Err(format!("{path} 子组件不能引用预览外框或根节点"));
        }
    }
    Ok(())
}

fn apply(assembly: &mut BasicCoreAssembly, session: &SessionId, raw: &str) -> Result<(), String> {
    let output = assembly
        .adapter
        .process_json(&mut assembly.runtime, session, raw);
    for frame in output {
        let reply: Value = serde_json::from_str(&frame).map_err(|_| "预览回执无法解析 /")?;
        if let Some(error) = reply.get("error") {
            let path = error["path"].as_str().unwrap_or("/");
            let message = error["message"].as_str().unwrap_or("消息无效");
            return Err(format!("校验失败 {path} · {message}")
                .chars()
                .take(180)
                .collect());
        }
    }
    Ok(())
}

fn wrap(mut message: Value, op: &str) -> Value {
    let body = &mut message[op];
    body["surfaceId"] = json!(SURFACE_ID);
    if op == "createSurface" && body.get("components").is_none() {
        body["components"] = json!([]);
    }
    if op != "updateDataModel"
        && let Some(nodes) = body["components"].as_array_mut()
    {
        for node in nodes.iter_mut() {
            if node["id"] == "root" {
                node["id"] = json!(PREVIEW);
            }
        }
        if op == "createSurface" {
            // Keep the user's default catalog intact, including when it isn't Basic.
            for mut node in gallery_chrome() {
                if node.get("@catalogId").is_none() {
                    node["@catalogId"] = json!(BASIC_CORE_V3_CATALOG_ID);
                }
                nodes.push(node);
            }
            nodes.push(json!({
                "id": "root", "component": "Column", "@catalogId": BASIC_CORE_V3_CATALOG_ID,
                "children": ["intro", "scope_caption", "case_table", PREVIEW]
            }));
        }
    }
    message
}

pub(super) fn build(
    session: &SessionId,
    create: &str,
    updates: &[String],
) -> Result<BasicCoreAssembly, String> {
    let init_error = |e: anyhow::Error| format!("预览初始化失败 / · {e}");
    let mut original = assemble_gallery_a2ui().map_err(init_error)?;
    let mut surface_id = String::new();
    let mut messages = Vec::new();
    let limit = original.adapter.config().max_envelope_bytes;
    for (i, raw) in std::iter::once(create)
        .chain(updates.iter().map(String::as_str))
        .enumerate()
    {
        let message = decode_envelope_json(raw, limit).map_err(|err| match err {
            A2uiJsonError::TooLarge { limit, .. } => format!("消息 / 超过 {limit} 字节上限"),
            A2uiJsonError::DuplicateField { line, column } => {
                format!("JSON 第 {line} 行第 {column} 列有重复字段")
            }
            A2uiJsonError::Syntax { line, column } => {
                format!("JSON 第 {line} 行第 {column} 列格式错误")
            }
        })?;
        let op = if i == 0 {
            "createSurface"
        } else if message.get("updateComponents").is_some() {
            "updateComponents"
        } else {
            "updateDataModel"
        };
        let body = message.get(op).ok_or_else(|| {
            if i == 0 {
                "首条消息必须是 /createSurface".to_owned()
            } else {
                "只接受 /updateComponents 或 /updateDataModel".to_owned()
            }
        })?;
        if i > 0 && body["surfaceId"] != surface_id {
            return Err(format!("/{op}/surfaceId 必须与创建消息一致"));
        }
        if op != "updateDataModel" {
            check_components(body, op)?;
        }
        apply(&mut original, session, raw)?;
        if i == 0 {
            surface_id = body["surfaceId"]
                .as_str()
                .ok_or("/createSurface/surfaceId 缺失")?
                .to_owned();
        }
        messages.push((message, op));
    }
    check_snapshot(&messages)?;
    // Only the private replay gets room for the Gallery column and its fixed
    // children. Every original message already passed the ordinary limits.
    let mut config = original.adapter.config().clone();
    let mut quota = original.runtime.quota();
    drop(original);
    let mut wrapped = Vec::with_capacity(messages.len());
    for (message, op) in messages {
        let raw = wrap(message, op).to_string();
        config.max_envelope_bytes = config.max_envelope_bytes.max(raw.len());
        wrapped.push(raw);
    }
    config.max_tree_depth += 1;
    quota.max_tree_depth += 1;
    quota.max_nodes_per_surface += GALLERY_CHROME_NODES + 1;
    let mut preview = assemble_gallery_with_limits(config, quota).map_err(init_error)?;
    for raw in wrapped {
        apply(&mut preview, session, &raw)?;
    }
    if preview
        .runtime
        .node_component_id(session, SURFACE_ID, &NodeKey::from(PREVIEW))
        .is_none()
    {
        return Err("/createSurface/components 未能挂载预览根节点".into());
    }
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_a2ui::BASIC_CORE_V2_CATALOG_ID;
    use tekes_ui_dynamic::AbsolutePath;

    fn create(root: Value) -> String {
        json!({"version":"1.0", "createSurface":{
            "surfaceId":"edited", "catalogId":BASIC_CORE_V2_CATALOG_ID,
            "dataModel":{"intro":"root"}, "components":[root]
        }})
        .to_string()
    }

    #[test]
    fn gallery_a2ui_live_preview_replays_original_ids_and_preserves_bound_data() {
        let session = SessionId::from("preview");
        let raw = create(json!({"id":"root","component":"Text","text":"before"}));
        let updates = [
            json!({"version":"1.0","updateDataModel":{"surfaceId":"edited","path":"/intro","value":"case_table"}}).to_string(),
            json!({"version":"1.0","updateComponents":{"surfaceId":"edited","components":[
                {"id":"root","component":"Text","text":{"@path":"/intro"}}
            ]}}).to_string(),
        ];
        let preview = build(&session, &raw, &updates).unwrap();
        assert!(
            preview
                .runtime
                .surface_instance(&session, "edited")
                .is_none()
        );
        for id in ["root", "case_table", PREVIEW] {
            assert!(
                preview
                    .runtime
                    .node_component_id(&session, SURFACE_ID, &NodeKey::from(id))
                    .is_some()
            );
        }
        let id = preview
            .runtime
            .node_component_id(&session, SURFACE_ID, &NodeKey::from(PREVIEW))
            .unwrap();
        let host = preview.runtime.surface_host(&session, SURFACE_ID).unwrap();
        let text = host
            .get(id)
            .unwrap()
            .component::<tekes_ui_controls::composition::TextContent>()
            .unwrap();
        assert_eq!(text.text(), "case_table");
        let data = preview.runtime.surface_data(&session, SURFACE_ID).unwrap();
        assert_eq!(
            data.get(&AbsolutePath::parse("/intro").unwrap())
                .unwrap()
                .as_str(),
            Some("case_table")
        );
    }

    #[test]
    fn gallery_a2ui_live_preview_keeps_the_full_wire_budget_for_create_and_update() {
        let session = SessionId::from("preview");
        let ordinary = assemble_gallery_a2ui().unwrap();
        assert_eq!(
            ordinary.adapter.config(),
            &tekes_ui_a2ui::A2uiConfig::default()
        );
        assert_eq!(
            ordinary.runtime.quota(),
            tekes_ui_dynamic::ResourceQuota::default()
        );
        let limit = ordinary.adapter.config().max_envelope_bytes;
        assert_eq!(limit, 1024 * 1024);
        let small = create(json!({"id":"root","component":"Text","text":"ok"}));
        let mut create: Value = serde_json::from_str(&small).unwrap();
        create["createSurface"]["dataModel"]["payload"] = json!("");
        let update = json!({"version":"1.0","updateDataModel":{
            "surfaceId":"edited","path":"/payload","value":""
        }});
        for (mut message, op, pointer) in [
            (create, "createSurface", "/createSurface/dataModel/payload"),
            (update, "updateDataModel", "/updateDataModel/value"),
        ] {
            let len = limit - message.to_string().len();
            *message.pointer_mut(pointer).unwrap() = json!("x".repeat(len));
            let raw = message.to_string();
            assert_eq!(raw.len(), limit);
            let wrapped_len = wrap(message, op).to_string().len();
            assert!(wrapped_len > limit);
            let replay = |input: &str| {
                if op == "createSurface" {
                    build(&session, input, &[])
                } else {
                    build(&session, &small, &[input.to_owned()])
                }
            };
            let preview = replay(&raw).unwrap();
            assert_eq!(preview.adapter.config().max_envelope_bytes, wrapped_len);
            let data = preview.runtime.surface_data(&session, SURFACE_ID).unwrap();
            assert_eq!(
                data.get(&AbsolutePath::parse("/payload").unwrap())
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .len(),
                len
            );
            assert_eq!(
                replay(&(raw + " ")).unwrap_err(),
                format!("消息 / 超过 {limit} 字节上限")
            );
        }
    }

    #[test]
    fn gallery_a2ui_live_preview_keeps_node_and_depth_boundaries() {
        let session = SessionId::from("preview");
        let quota = tekes_ui_dynamic::ResourceQuota::default();
        let tree = |count: usize, depth: usize| {
            // A chain of 'depth' edges with remaining leaves beside the chain.
            let mut children = vec!["n1".to_owned()];
            children.extend((depth + 1..count).map(|i| format!("n{i}")));
            let mut nodes = vec![json!({"id":"root","component":"Column","children":children})];
            for i in 1..count {
                let id = format!("n{i}");
                nodes.push(if i < depth {
                    json!({"id":id,"component":"Column","children":[format!("n{}", i + 1)]})
                } else {
                    json!({"id":id,"component":"Text","text":"ok"})
                });
            }
            json!({"version":"1.0","createSurface":{
                "surfaceId":"edited","catalogId":BASIC_CORE_V2_CATALOG_ID,"components":nodes
            }})
            .to_string()
        };
        let count = quota.max_nodes_per_surface;
        let depth = quota.max_tree_depth;
        let preview = build(&session, &tree(count, depth), &[]).unwrap();
        assert_eq!(
            preview.runtime.quota(),
            tekes_ui_dynamic::ResourceQuota {
                max_tree_depth: depth + 1,
                max_nodes_per_surface: count + 4,
                ..quota
            }
        );
        assert_eq!(preview.adapter.config().max_tree_depth, depth + 1);
        for i in [depth, count - 1] {
            assert!(
                preview
                    .runtime
                    .node_component_id(&session, SURFACE_ID, &NodeKey(format!("n{i}")))
                    .is_some()
            );
        }
        assert!(
            build(&session, &tree(count + 1, 1), &[])
                .unwrap_err()
                .contains("max_nodes_per_surface")
        );
        assert!(
            build(&session, &tree(depth + 2, depth + 1), &[])
                .unwrap_err()
                .contains("depth exceeded")
        );
    }

    #[test]
    fn gallery_a2ui_live_preview_rejects_ambiguous_or_unsafe_edits() {
        let session = SessionId::from("preview");
        let raw = create(json!({"id":"root","component":"Text","text":"ok"}));
        let duplicate = raw.replace(r#""text":"ok""#, r#""text":"ok","te\u0078t":"again""#);
        assert!(
            build(&session, &duplicate, &[])
                .unwrap_err()
                .contains("重复字段")
        );
        let private = r#"{
"密":"secret","\u5bc6":2}"#;
        assert_eq!(
            build(&session, private, &[]).unwrap_err(),
            "JSON 第 2 行第 14 列有重复字段"
        );
        for update in [
            json!({"deleteSurface":{"surfaceId":"edited"},"version":"1.0"}),
            json!({"updateDataModel":{"surfaceId":"other","path":"/intro","value":1},"version":"1.0"}),
            json!({"updateComponents":{"surfaceId":"edited","components":[{"id":"intro","component":"Text","text":"shadow"}]},"version":"1.0"}),
            json!({"updateComponents":{"surfaceId":"edited","components":[{"id":"other","component":"GalleryCaseTable","@catalogId":super::super::OPS_CATALOG_ID}]},"version":"1.0"}),
        ] {
            assert!(
                build(&session, &raw, &[update.to_string()]).is_err(),
                "{update}"
            );
        }
        let incomplete = create(json!({"id":"root","component":"Column","children":["missing"]}));
        assert!(build(&session, &incomplete, &[]).is_err());
        let bad = create(json!({"id":"root","component":"Text","text":42}));
        assert!(
            build(&session, &bad, &[])
                .unwrap_err()
                .contains("/createSurface/components")
        );
        assert!(build(&session, &raw, &[]).is_ok());
    }
}
