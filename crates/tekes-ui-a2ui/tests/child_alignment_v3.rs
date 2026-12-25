//! #573: TekesUI v3 component metadata, independent of Basic's container align.
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    BASIC_CORE_V1_CATALOG_ID as V1, BASIC_CORE_V2_CATALOG_ID as V2, BASIC_CORE_V3_CATALOG_ID as V3,
    BasicCoreAssembly, assemble_basic_core_v3, basic_core_v1_catalog_definition,
    basic_core_v2_catalog_definition, validate_catalog_definition,
};
use tekes_ui_controls::{ButtonTextAlign, ButtonTextRenderer};
use tekes_ui_dynamic::{DynamicSurfaceMutation, NodeKey, ProtocolAdapter, SessionId};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Spacing, Theme, proposal};

struct Text;
impl ButtonTextRenderer for Text {
    fn measure(&mut self, value: &str, _: proposal::TextRole, width: f32) -> Size {
        Size::new((value.len() as f32 * 8.).min(width), 20.)
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        _: &str,
        _: proposal::TextRole,
        _: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
    }
}

fn label(id: &str, align: &str) -> Value {
    json!({"id":id,"component":"Text","text":"label","@metadata":{"extensions":{"org_tekes_cross_axis_align":align}}})
}

fn session() -> SessionId {
    SessionId::from("alignment")
}

fn create(nodes: Value) -> BasicCoreAssembly {
    let mut app =
        assemble_basic_core_v3(Default::default(), Default::default(), Default::default()).unwrap();
    send(
        &mut app,
        json!({"createSurface":{"surfaceId":"s","catalogId":V3,"components":nodes}}),
    );
    app
}

fn send(app: &mut BasicCoreAssembly, mut msg: Value) {
    msg["version"] = json!("1.0");
    let out = app
        .adapter
        .process_json(&mut app.runtime, &session(), &msg.to_string());
    assert!(out.is_empty(), "{msg}: {out:?}");
}

fn render(app: &mut BasicCoreAssembly, width: f32, height: f32) {
    let rect = Rect::new(12., 16., width, height);
    app.runtime
        .render_surface(
            &session(),
            "s",
            &mut Scene::default(),
            &mut Text,
            rect,
            rect,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
}

fn frame(app: &BasicCoreAssembly, id: &str) -> Rect {
    let id = app
        .runtime
        .node_component_id(&session(), "s", &NodeKey::from(id))
        .unwrap();
    app.runtime
        .surface_host(&session(), "s")
        .unwrap()
        .get(id)
        .unwrap()
        .frame()
}

#[test]
fn row_overrides_use_the_allocated_height_and_projected_order() {
    let mut app = create(json!([
        {"id":"root","component":"Column","children":["row"]},
        {"id":"row","component":"Row","weight":1,"children":["missing","a","b","c","d","e"]},
        label("a","start"),label("b","center"),label("c","end"),label("d","stretch"),
        {"id":"e","component":"Text","text":"label","@metadata":{"extensions":{"org_tekes_unknown":"end"}}}
    ]));
    for loaded in [false, true] {
        if loaded {
            send(
                &mut app,
                json!({"updateComponents":{"surfaceId":"s","components":[label("missing","end")]}}),
            );
        }
        render(&mut app, 400., 100.);
        let row = frame(&app, "row");
        assert_eq!(row.size.height, 100.);
        for (id, offset, height) in [
            ("a", 0., 20.),
            ("b", 40., 20.),
            ("c", 80., 20.),
            ("d", 0., 100.),
            ("e", 0., 100.),
        ] {
            let child = frame(&app, id);
            assert_eq!(child.min_y() - row.min_y(), offset, "{id}");
            assert_eq!(child.size.height, height, "{id}");
        }
        assert_eq!(
            frame(&app, "b").min_x() - frame(&app, "a").max_x(),
            Spacing::Regular.value()
        );
        if loaded {
            assert_eq!(frame(&app, "missing").max_y(), row.max_y());
        }
    }
}

#[test]
fn column_overrides_and_nested_weight_survive_parent_reordering_and_clear_on_replacement() {
    let mut app = create(json!([
        {"id":"root","component":"Column","align":"end","children":["a","b","c","d","nested"]},
        label("a","start"),label("b","center"),label("c","end"),label("d","stretch"),
        {"id":"nested","component":"Row","weight":1,"children":["inner"],"@metadata":{"extensions":{"org_tekes_cross_axis_align":"center"}}},
        {"id":"inner","component":"Text","text":"label"}
    ]));
    render(&mut app, 200., 300.);
    let root = frame(&app, "root");
    for (id, offset, width) in [
        ("a", 0., 40.),
        ("b", 80., 40.),
        ("c", 160., 40.),
        ("d", 0., 200.),
        ("nested", 80., 40.),
    ] {
        let child = frame(&app, id);
        assert_eq!(child.min_x() - root.min_x(), offset, "{id}");
        assert_eq!(child.size.width, width, "{id}");
    }
    assert_eq!(frame(&app, "nested").max_y(), root.max_y());
    send(
        &mut app,
        json!({"updateComponents":{"surfaceId":"s","components":[
        {"id":"root","component":"Column","align":"end","children":["d","b","a","c","nested"]}]}}),
    );
    render(&mut app, 200., 300.);
    assert_eq!(frame(&app, "d").size.width, 200.);
    assert_eq!(frame(&app, "a").min_x(), root.min_x());
    send(
        &mut app,
        json!({"updateComponents":{"surfaceId":"s","components":[{"id":"a","component":"Text","text":"label"}]}}),
    );
    render(&mut app, 200., 300.);
    assert_eq!(frame(&app, "a").max_x(), root.max_x());
    send(
        &mut app,
        json!({"updateComponents":{"surfaceId":"s","components":[
        {"id":"root","component":"Column","align":"start","children":["d","b","a","c","nested"]}]}}),
    );
    render(&mut app, 200., 300.);
    assert_eq!(frame(&app, "a").min_x(), root.min_x());
    assert_eq!(frame(&app, "c").max_x(), root.max_x());
}

#[test]
fn template_uses_every_actual_repeat_then_switches_to_static_children() {
    let mut app = create(json!([
        {"id":"root","component":"Column","children":{"componentId":"tpl","path":"/rows"}},
        label("tpl","center")
    ]));
    let root = app
        .runtime
        .node_component_id(&session(), "s", &NodeKey::from("root"))
        .unwrap();
    for count in [1, 3, 2] {
        let rows = vec![json!({}); count];
        send(
            &mut app,
            json!({"updateDataModel":{"surfaceId":"s","path":"/rows","value":rows}}),
        );
        render(&mut app, 200., 250.);
        let nodes = app
            .runtime
            .surface_host(&session(), "s")
            .unwrap()
            .semantics();
        let children: Vec<_> = nodes
            .iter()
            .filter(|node| node.parent == Some(root))
            .collect();
        assert_eq!(children.len(), count);
        for node in children {
            assert_eq!(node.frame.min_x(), 92.);
            assert_eq!(node.frame.size.width, 40.);
        }
    }
    send(
        &mut app,
        json!({"updateComponents":{"surfaceId":"s","components":[
        {"id":"root","component":"Column","children":["a"]},
        {"id":"a","component":"Text","text":"label"}]}}),
    );
    render(&mut app, 200., 250.);
    assert_eq!(frame(&app, "a").size.width, 200.);
}

#[test]
fn failed_updates_leave_the_layout_and_focused_mount_untouched() {
    let mut app = create(json!([
        {"id":"root","component":"Column","children":["a","edit"]},
        label("a","start"),{"id":"edit","component":"CheckBox","label":"Keep","value":true}
    ]));
    render(&mut app, 200., 200.);
    let edit = app
        .runtime
        .node_component_id(&session(), "s", &NodeKey::from("edit"))
        .unwrap();
    let host = app.runtime.surface_host_mut(&session(), "s").unwrap();
    host.focus(Some(edit), true);
    let mount = host.get(edit).unwrap().mount_identity();
    let before = frame(&app, "a");
    for invalid in [
        json!("baseline"),
        Value::Null,
        json!({"@path":"/align"}),
        json!(1),
    ] {
        let mut child = label("a", "end");
        child["@metadata"]["extensions"]["org_tekes_cross_axis_align"] = invalid;
        let msg =
            json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[child]}});
        let out = app
            .adapter
            .process_json(&mut app.runtime, &session(), &msg.to_string());
        assert_eq!(out.len(), 1);
        let response: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(response["error"]["code"], "VALIDATION_FAILED");
        assert_eq!(
            response["error"]["path"],
            "/components/a/@metadata/extensions/org_tekes_cross_axis_align"
        );
        render(&mut app, 200., 200.);
        assert_eq!(frame(&app, "a"), before);
    }
    send(
        &mut app,
        json!({"updateComponents":{"surfaceId":"s","components":[label("a","end")]}}),
    );
    render(&mut app, 200., 200.);
    assert_eq!(frame(&app, "a").max_x(), frame(&app, "root").max_x());
    let host = app.runtime.surface_host(&session(), "s").unwrap();
    assert_eq!(host.focused(), Some(edit));
    assert_eq!(host.get(edit).unwrap().mount_identity(), mount);
}

#[test]
fn parent_catalog_controls_extension_and_wire_properties_are_not_an_escape_hatch() {
    let mut adapter =
        assemble_basic_core_v3(Default::default(), Default::default(), Default::default())
            .unwrap()
            .adapter;
    for definition in [
        basic_core_v1_catalog_definition(),
        basic_core_v2_catalog_definition(),
    ] {
        adapter
            .register_catalog_metadata(validate_catalog_definition(&definition).unwrap())
            .unwrap();
    }
    for (parent, child, applied) in [
        (V1, V3, false),
        (V2, V3, false),
        (V3, V2, true),
        (V3, V1, true),
    ] {
        let mut item = label("a", "end");
        item["@catalogId"] = json!(child);
        let msg = json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":parent,"components":[
            {"id":"root","component":"Row","children":["a"]},item]}});
        let DynamicSurfaceMutation::CreateSurface { initial_nodes, .. } =
            adapter.decode(msg.to_string()).unwrap()
        else {
            panic!("expected createSurface")
        };
        let root = initial_nodes
            .iter()
            .find(|node| node.key.0 == "root")
            .unwrap();
        assert_eq!(root.props.contains_key("__cross_axis_align"), applied);
    }
    for key in ["alignSelf", "__cross_axis_align"] {
        let mut root = json!({"id":"root","component":"Row","children":["a"]});
        root[key] = json!("end");
        let msg = json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":V3,"components":[root,label("a","center")]}});
        assert!(adapter.decode(msg.to_string()).is_err());
    }
}
