//! #573: ChoicePicker flow and input through the opt-in v3 assembly.
use std::rc::Rc;

use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, BASIC_CORE_V3_CATALOG_ID, BasicCoreAssembly, assemble_basic_core_v3,
};
use tekes_ui_controls::composition::{
    AccessibilityAction, ComponentId, ContentEvent, ContentRole, SemanticNode,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::SessionId;
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

// Deterministic CPU metrics, with real SearchFieldContent support.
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
        let width = text.chars().count() as f32 * 8.0;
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
    fn new(component: Value) -> Self {
        let mut s = Self {
            asm: assemble_basic_core_v3(Default::default(), Default::default(), Default::default())
                .unwrap(),
            session: SessionId::from("chips"),
        };
        s.send(
            json!({"createSurface":{"surfaceId":"s","catalogId":BASIC_CORE_V3_CATALOG_ID,
            "sendDataModel":true,"dataModel":{"picked":["a"]},"components":[component]}}),
        );
        s
    }
    fn send(&mut self, mut msg: Value) {
        msg["version"] = json!(A2UI_PROTOCOL_VERSION);
        let out =
            self.asm
                .adapter
                .process_json(&mut self.asm.runtime, &self.session, &msg.to_string());
        assert!(out.is_empty(), "{msg}: {out:?}");
    }
    fn render(&mut self, width: f32) {
        let frame = Rect::new(0., 0., width, 480.);
        for theme in Theme::ALL {
            self.asm
                .runtime
                .render_surface(
                    &self.session,
                    "s",
                    &mut Scene::default(),
                    &mut CpuTextHost,
                    frame,
                    frame,
                    Palette::from(theme),
                )
                .unwrap();
        }
    }
    fn nodes(&self) -> Vec<SemanticNode> {
        self.asm
            .runtime
            .surface_host(&self.session, "s")
            .unwrap()
            .semantics()
    }
    fn flow(&self) -> SemanticNode {
        self.nodes()
            .into_iter()
            .find(|node| {
                node.parts.iter().any(|part| {
                    matches!(
                        part.semantics.role,
                        ContentRole::Checkbox | ContentRole::RadioButton
                    )
                })
            })
            .expect("chip semantics")
    }
    fn event(&mut self, event: ContentEvent) {
        let out =
            self.asm
                .adapter
                .dispatch_event_json(&mut self.asm.runtime, &self.session, "s", &event);
        assert!(out.is_empty(), "{event:?}: {out:?}");
    }
    fn focus(&mut self, id: ComponentId) {
        let host = self
            .asm
            .runtime
            .surface_host_mut(&self.session, "s")
            .unwrap();
        host.focus(Some(id), true);
        assert_eq!(host.focused(), Some(id));
    }
    fn ax(&mut self, id: ComponentId, index: usize, action: AccessibilityAction) -> bool {
        let snapshot = self
            .asm
            .runtime
            .capture_composing_snapshot(&self.session, "s");
        let response = self
            .asm
            .runtime
            .surface_host_mut(&self.session, "s")
            .unwrap()
            .accessibility_action(id, Some(index), action);
        let out = self.asm.adapter.sync_borrowed_host_json(
            &mut self.asm.runtime,
            &self.session,
            "s",
            &snapshot,
            false,
            Vec::new(),
        );
        assert!(out.is_empty(), "{out:?}");
        response.consumed
    }
    fn selected(&self) -> Value {
        self.asm
            .adapter
            .renderer_data_model_json(&self.asm.runtime, &self.session)["surfaces"]["s"]["picked"]
            .clone()
    }
}

fn picker(multiple: bool, filterable: bool) -> Value {
    let variant = if multiple {
        "multipleSelection"
    } else {
        "mutuallyExclusive"
    };
    json!({"id":"root","component":"ChoicePicker","label":"Group","displayStyle":"chips",
        "variant":variant,"filterable":filterable,"value":{"@path":"/picked"},
        "options":[{"label":"Alpha","value":"a"},{"label":"Bravo","value":"b"},{"label":"Charlie","value":"c"}]})
}

#[test]
fn wraps_at_available_width_and_clicks_exactly_one_item() {
    let mut s = Surface::new(picker(true, false));
    s.render(560.);
    let wide = s.flow();
    assert_eq!(wide.parts.len(), 3);
    assert!(wide.parts.windows(2).all(
        |p| p[0].frame.min_y() == p[1].frame.min_y() && p[0].frame.max_x() < p[1].frame.min_x()
    ));
    s.render(120.);
    let narrow = s.flow();
    assert_eq!(narrow.id, wide.id);
    assert!(narrow.frame.size.height > wide.frame.size.height);
    assert!(
        narrow
            .parts
            .windows(2)
            .all(|p| p[0].frame.max_y() < p[1].frame.min_y())
    );
    assert!(
        narrow
            .parts
            .iter()
            .all(|p| p.frame.max_x() <= 120. && p.frame.min_x() >= 0.)
    );
    let point = narrow.parts[1].frame.center();
    s.event(ContentEvent::PointerDown(point));
    s.event(ContentEvent::PointerUp(narrow.parts[2].frame.center()));
    assert_eq!(s.selected(), json!(["a"]));
    s.event(ContentEvent::PointerDown(point));
    s.event(ContentEvent::PointerUp(point));
    assert_eq!(s.selected(), json!(["a", "b"]));
    s.render(120.);
    let after = s.flow();
    assert_eq!(after.parts[1].frame, narrow.parts[1].frame);
    assert_eq!(after.parts[1].semantics.value.as_deref(), Some("on"));
    s.event(ContentEvent::Key {
        key: ControlKey::Space,
        down: true,
    });
    s.event(ContentEvent::Key {
        key: ControlKey::Space,
        down: false,
    });
    assert_eq!(s.selected(), json!(["a"]));
}

#[test]
fn radio_navigation_options_reorder_and_remote_selection_preserve_keyboard_owner() {
    let mut component = picker(false, false);
    component["@accessibility"] = json!({"label":"Priority","description":"Pick one"});
    let mut s = Surface::new(component.clone());
    s.render(320.);
    let owner = s.flow();
    assert_eq!(owner.semantics.role, ContentRole::RadioGroup);
    assert!(s.nodes().iter().any(|n| n.semantics.name == "Priority"
        && n.semantics.description.as_deref() == Some("Pick one")));
    assert!(owner.parts[0].semantics.selected);
    s.focus(owner.id);
    s.event(ContentEvent::Key {
        key: ControlKey::Right,
        down: true,
    });
    assert_eq!(s.selected(), json!(["b"]));
    component["options"] = json!([{"label":"Beta","value":"b"},{"label":"Alpha","value":"a"}]);
    s.send(json!({"updateComponents":{"surfaceId":"s","components":[component]}}));
    s.render(320.);
    let updated = s.flow();
    assert_eq!(updated.id, owner.id);
    assert!(updated.focused && updated.parts[0].focused && updated.parts[0].semantics.selected);
    assert_eq!(updated.parts[0].semantics.name, "Beta");
    assert!(!s.ax(owner.id, owner.parts[0].index, AccessibilityAction::Press));
    s.send(json!({"updateDataModel":{"surfaceId":"s","path":"/picked","value":["a"]}}));
    s.render(320.);
    let updated = s.flow();
    assert!(
        updated.focused
            && updated.parts[1].semantics.selected
            && !updated.parts[0].semantics.selected
    );
    assert!(s.ax(
        updated.id,
        updated.parts[0].index,
        AccessibilityAction::Press
    ));
    assert_eq!(s.selected(), json!(["b"]));
}

#[test]
fn filtered_multiselect_preserves_hidden_values_and_visible_semantic_state() {
    let mut s = Surface::new(picker(true, true));
    s.render(350.);
    let search = s
        .nodes()
        .iter()
        .find(|n| n.semantics.role == ContentRole::SearchInput)
        .unwrap()
        .id;
    let original = s.flow();
    s.focus(search);
    s.event(ContentEvent::Commit {
        text: "br".to_owned(),
        replacement: None,
    });
    s.render(350.);
    let filtered = s.flow();
    assert_eq!(filtered.parts.len(), 1);
    assert_eq!(filtered.parts[0].semantics.name, "Bravo");
    assert_eq!(filtered.parts[0].semantics.role, ContentRole::Checkbox);
    assert!(!s.ax(
        original.id,
        original.parts[0].index,
        AccessibilityAction::Press
    ));
    assert_eq!(s.selected(), json!(["a"]));
    assert!(s.ax(
        filtered.id,
        filtered.parts[0].index,
        AccessibilityAction::Focus
    ));
    assert!(s.ax(
        filtered.id,
        filtered.parts[0].index,
        AccessibilityAction::Press
    ));
    assert_eq!(s.selected(), json!(["a", "b"]));
    s.render(350.);
    let after = s.flow();
    assert_eq!(after.parts.len(), 1);
    assert!(after.parts[0].focused && after.parts[0].semantics.selected);
}

#[test]
fn validation_changes_do_not_remount_or_steal_focus() {
    let mut component = picker(true, false);
    component["@checks"] = json!([{"condition":{"@call":"required","args":{"value":{"@path":"/picked"}}},"message":"Pick one"}]);
    let mut s = Surface::new(component);
    s.render(380.);
    let flow = s.flow();
    s.focus(flow.id);
    for invalid in [true, false] {
        s.event(ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        });
        s.render(380.);
        assert_eq!(
            s.nodes().iter().any(|node| node.semantics.invalid
                && node.semantics.description.as_deref() == Some("Pick one")),
            invalid
        );
        let current = s.flow();
        assert_eq!(current.id, flow.id);
        assert!(current.focused && current.parts[0].focused);
    }
}
