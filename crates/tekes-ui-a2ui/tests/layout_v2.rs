//! #573: exercise real mounted frames through the opt-in A2UI v2 catalog.
use std::rc::Rc;

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, BASIC_CORE_V2_CATALOG_ID, BasicCoreAssembly, assemble_basic_core_v2,
};
use tekes_ui_controls::composition::{ComponentId, Content};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{NodeKey, SessionId};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Spacing, Theme, proposal};

// Deterministic CPU metrics, including width-sensitive wrapping for weighted labels.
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
        let width = text.len() as f32 * 8.0;
        Size::new(
            width.min(max_width),
            20.0 * (width / max_width.max(1.0)).ceil().max(1.0),
        )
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

struct Surface {
    asm: BasicCoreAssembly,
    session: SessionId,
}

impl Surface {
    fn new(components: Value) -> Self {
        let mut surface = Self {
            asm: assemble_basic_core_v2(Default::default(), Default::default(), Default::default())
                .unwrap(),
            session: SessionId::from("v2"),
        };
        surface.send(json!({"createSurface": {"surfaceId": "s", "catalogId": BASIC_CORE_V2_CATALOG_ID, "components": components}}));
        surface
    }

    fn send(&mut self, mut msg: Value) {
        msg["version"] = json!(A2UI_PROTOCOL_VERSION);
        let out =
            self.asm
                .adapter
                .process_json(&mut self.asm.runtime, &self.session, &msg.to_string());
        assert!(out.is_empty(), "{msg} produced {out:?}");
    }

    fn update(&mut self, components: Value) {
        self.send(json!({"updateComponents": {"surfaceId":"s", "components":components}}));
    }

    fn render(&mut self, width: f32, height: f32) {
        let frame = Rect::new(0., 0., width, height);
        self.asm
            .runtime
            .render_surface(
                &self.session,
                "s",
                &mut Scene::default(),
                &mut CpuTextHost,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .unwrap();
    }

    fn id(&self, node: &str) -> ComponentId {
        self.asm
            .runtime
            .node_component_id(&self.session, "s", &NodeKey::from(node))
            .unwrap()
    }

    fn node(&self, key: &str) -> &Content {
        self.asm
            .runtime
            .surface_host(&self.session, "s")
            .unwrap()
            .get(self.id(key))
            .unwrap()
    }

    fn frame(&self, key: &str) -> Rect {
        self.node(key).frame()
    }
}

#[track_caller]
fn near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 0.01,
        "got {actual}, expected {expected}"
    );
}

#[test]
fn weights_reserve_fixed_items_and_gaps_on_both_axes() {
    let gap = Spacing::Regular.value();
    let mut s = Surface::new(json!([
        {"id":"root","component":"Column","children":["row","fixed","tail"],"justify":"spaceEvenly"},
        {"id":"row","component":"Row","children":["a","b"],"weight":1,"align":"center"},
        {"id":"a","component":"Text","text":"ABCDEFGHIJKLMNOPQRSTUVWXYZ","weight":1.0e308},
        {"id":"b","component":"Text","text":"B","weight":1.0e308},
        {"id":"fixed","component":"Text","text":"C"},
        {"id":"tail","component":"Text","text":"D","weight":3}
    ]));
    s.render(200. + gap, 420. + 2. * gap);
    near(s.frame("row").size.height, 100.);
    near(s.frame("fixed").origin.y, 100. + gap);
    near(s.frame("tail").origin.y, 120. + 2. * gap);
    near(s.frame("tail").size.height, 300.);
    near(s.frame("a").size.width, 100.);
    near(s.frame("a").size.height, 60.);
    near(s.frame("a").origin.y, 20.);
    near(s.frame("b").origin.x, 100. + gap);
    near(s.frame("b").size.width, 100.);
    near(s.frame("b").origin.y, 40.);

    // A fixed label alone exceeds the available height.
    s.render(200., 10.);
    near(s.frame("row").size.height, 0.);
    near(s.frame("tail").size.height, 0.);
    near(s.frame("fixed").size.height, 20.);
}

#[test]
fn weight_edits_and_sibling_changes_retain_the_focused_editor() {
    let gap = Spacing::Regular.value();
    let field = |weight: f64| json!({"id":"edit","component":"TextField","label":"Name","value":{"@path":"/name"},"weight":weight});
    let mut s = Surface::new(json!([
        {"id":"root","component":"Row","children":["edit","label","other"],"justify":"stretch"},
        field(1.),
        {"id":"label","component":"Column","children":["caption"]},
        {"id":"caption","component":"Text","text":"abc"},
        {"id":"other","component":"Text","text":"D","weight":3}
    ]));
    s.render(624. + 2. * gap, 48.);
    near(s.frame("edit").size.width, 150.);
    near(s.frame("label").origin.x, 150. + gap);
    near(s.frame("other").size.width, 450.);
    let edit = s.id("edit");
    let mount = s.node("edit").mount_identity();
    s.asm
        .runtime
        .surface_host_mut(&s.session, "s")
        .unwrap()
        .focus(Some(edit), true);
    s.update(json!([field(3.)]));
    s.render(624. + 2. * gap, 48.);
    near(s.frame("edit").size.width, 300.);
    s.update(json!([
        {"id":"root","component":"Row","children":["other","edit","new"]},
        {"id":"new","component":"Text","text":"E","weight":6}
    ]));
    s.render(600. + 2. * gap, 48.);
    near(s.frame("edit").origin.x, 150. + gap);
    near(s.frame("new").size.width, 300.);
    s.update(json!([
        {"id":"root","component":"Row","children":["edit","other"]},
        {"id":"other","component":"Text","text":"D"}
    ]));
    s.render(600. + gap, 48.);
    near(s.frame("edit").size.width, 592.);
    assert_eq!(s.node("edit").mount_identity(), mount);
    assert_eq!(
        s.asm
            .runtime
            .surface_host(&s.session, "s")
            .unwrap()
            .focused(),
        Some(edit)
    );
}

#[test]
fn extended_justify_distributes_extra_after_intrinsic_sizes_and_standard_gaps() {
    let gap = Spacing::Regular.value();
    for axis in ["Row", "Column"] {
        let horizontal = axis == "Row";
        let main = |r: Rect| {
            if horizontal {
                (r.origin.x, r.size.width)
            } else {
                (r.origin.y, r.size.height)
            }
        };
        let root = |justify: &str, children: Value| json!({"id":"root","component":axis,"justify":justify,"children":children});
        let mut s = Surface::new(json!([
            root("spaceAround", json!(["a","b"])),
            {"id":"a","component":"Text","text":"A"},
            {"id":"b","component":"Text","text":"BBB"}
        ]));
        let (a, b) = if horizontal { (8., 24.) } else { (20., 20.) };
        let size = a + b + gap + 120.;
        for (mode, edge, between, grow) in [
            ("spaceAround", 30., 60., 0.),
            ("spaceEvenly", 40., 40., 0.),
            ("stretch", 0., 0., 60.),
        ] {
            s.update(json!([root(mode, json!(["a", "b"]))]));
            s.render(size, size);
            assert_eq!(main(s.frame("root")).1, size, "{axis}.{mode} allocation");
            let (x, w) = main(s.frame("a"));
            let (y, h) = main(s.frame("b"));
            near(x, edge);
            near(w, a + grow);
            near(y, x + w + gap + between);
            near(h, b + grow);
            near(size - y - h, edge);
        }
        for mode in ["spaceAround", "spaceEvenly", "stretch"] {
            s.update(json!([root(mode, json!(["a"]))]));
            s.render(size, size);
            let (x, w) = main(s.frame("a"));
            near(w, if mode == "stretch" { size } else { a });
            near(x, (size - w) / 2.);
        }
    }
}

#[test]
fn template_weights_follow_actual_repeat_count() {
    let mut s = Surface::new(json!([
        {"id":"root","component":"Column","children":{"componentId":"tpl","path":"/rows"}},
        {"id":"tpl","component":"Text","text":{"@path":"title"},"weight":0.25}
    ]));
    for count in [2, 3, 1] {
        let rows = vec![json!({"title":"item"}); count];
        s.send(json!({"updateDataModel":{"surfaceId":"s","path":"/rows","value":rows}}));
        s.render(160., 240.);
        let root = s.id("root");
        let nodes = s
            .asm
            .runtime
            .surface_host(&s.session, "s")
            .unwrap()
            .semantics();
        let children: Vec<_> = nodes.iter().filter(|n| n.parent == Some(root)).collect();
        assert_eq!(children.len(), count);
        let gap = Spacing::Regular.value();
        let height = (240. - (count - 1) as f32 * gap) / count as f32;
        for (i, child) in children.iter().enumerate() {
            near(child.frame.size.height, height);
            near(child.frame.origin.y, i as f32 * (height + gap));
        }
    }
}

#[test]
fn nested_card_row_distributes_inside_its_own_bounds_after_resize() {
    let mut s = Surface::new(json!([
        {"id":"root","component":"Column","children":["heading","ticket"]},
        {"id":"heading","component":"Text","text":"Title"},
        {"id":"ticket","component":"Card","child":"body"},
        {"id":"body","component":"Column","children":["details"]},
        {"id":"details","component":"Row","justify":"spaceEvenly","children":["number","owner","due"]},
        {"id":"number","component":"Text","text":"abc"},
        {"id":"owner","component":"Text","text":"defgh"},
        {"id":"due","component":"Text","text":"i"}
    ]));
    for width in [350., 600.] {
        s.render(width, 300.);
        let row = s.frame("details");
        let gap = Spacing::Regular.value();
        let extra = (row.size.width - 72. - gap * 2.) / 4.;
        assert!(extra > 0., "details must receive the card's inner width");
        let first = s.frame("number");
        let middle = s.frame("owner");
        let last = s.frame("due");
        near(first.min_x() - row.min_x(), extra);
        near(middle.min_x() - first.max_x(), gap + extra);
        near(last.min_x() - middle.max_x(), gap + extra);
        near(row.max_x() - last.max_x(), extra);
    }
}
