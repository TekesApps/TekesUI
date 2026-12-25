//! A local-only field is mounted through the actual adapter and ContentHost.
use serde_json::{Value, json};
use std::rc::Rc;
use tekes_ui_a2ui::{
    A2uiAdapter, SECURE_INPUT_CATALOG_ID, SecureSubmitSink, build_secure_input_catalog,
    secure_input_catalog_definition, validate_catalog_definition,
};
use tekes_ui_controls::composition::{
    AccessibilityAction, ComponentId, ContentEvent, ContentKeyEvent,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{
    DynamicRuntime, LocalCatalogRegistry, NodeKey, SessionId, SurfaceInstanceKey,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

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

use std::cell::RefCell;
use tekes_ui_controls::TextEditCommand;

const MARKER: &str = "local-secret-042";
#[derive(Default)]
struct Sink(RefCell<Vec<(SurfaceInstanceKey, ComponentId)>>);
impl SecureSubmitSink for Sink {
    fn submitted(&self, surface: &SurfaceInstanceKey, id: ComponentId, value: &str) {
        assert!(value == MARKER);
        self.0.borrow_mut().push((surface.clone(), id));
    }
}
struct Fixture {
    adapter: A2uiAdapter,
    runtime: DynamicRuntime,
    session: SessionId,
    sink: Rc<Sink>,
}
impl Fixture {
    fn new() -> Self {
        let sink = Rc::new(Sink::default());
        let mut registry = LocalCatalogRegistry::new();
        registry
            .register_catalog(build_secure_input_catalog(sink.clone()))
            .unwrap();
        let mut adapter = A2uiAdapter::new(Default::default());
        adapter
            .register_catalog_metadata(
                validate_catalog_definition(&secure_input_catalog_definition()).unwrap(),
            )
            .unwrap();
        Self {
            adapter,
            runtime: DynamicRuntime::new(registry, Default::default()),
            session: SessionId::from("private"),
            sink,
        }
    }
    fn send(&mut self, msg: Value) -> Vec<String> {
        self.adapter
            .process_json(&mut self.runtime, &self.session, &msg.to_string())
    }
    fn create(&mut self, value: Value) -> Vec<String> {
        self.send(json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":SECURE_INPUT_CATALOG_ID,"components":[{"id":"root","component":"TextField","value":value,"label":"密码","variant":"obscured"}]}}))
    }
    fn mount(&mut self) -> ComponentId {
        let output = self.create(json!(""));
        assert!(output.is_empty(), "{output:?}");
        let id = self
            .runtime
            .node_component_id(&self.session, "s", &NodeKey::from("root"))
            .unwrap();
        let frame = Rect::new(0., 0., 360., 90.);
        self.runtime
            .render_surface(
                &self.session,
                "s",
                &mut Scene::new(),
                &mut CpuTextHost,
                frame,
                frame,
                Palette::from(Theme::ALL[0]),
            )
            .unwrap();
        let host = self.runtime.surface_host_mut(&self.session, "s").unwrap();
        host.set_window_active(true);
        assert!(host.focus(Some(id), true));
        assert!(host.focused_sensitive_text_input());
        id
    }
    fn event(&mut self, event: ContentEvent) {
        assert!(!format!("{event:?}").contains(MARKER));
        let output =
            self.adapter
                .dispatch_event_json(&mut self.runtime, &self.session, "s", &event);
        assert!(output.is_empty());
    }
    fn type_text(&mut self, s: &str) {
        self.event(ContentEvent::Commit {
            text: s.into(),
            replacement: None,
        })
    }
    fn raw(&mut self, key: Option<ControlKey>, native_code: u16, s: &str, repeat: bool) {
        self.event(ContentEvent::KeyInput(ContentKeyEvent {
            key,
            down: true,
            repeat,
            modifiers: Default::default(),
            native_code,
            characters: s.into(),
            characters_ignoring_modifiers: s.into(),
        }))
    }
    fn submit(&mut self) {
        self.raw(Some(ControlKey::Enter), 36, "\r", false)
    }
    fn check(&self, id: ComponentId, n: usize) {
        let host = self.runtime.surface_host(&self.session, "s").unwrap();
        assert!(host.text_input_snapshot().unwrap().text == "•".repeat(n));
        assert!(!format!("{host:?}").contains(MARKER));
        assert!(!format!("{:?}", host.semantics()).contains(MARKER));
        assert!(self.runtime.draft_state(&self.session, "s", id).is_none());
        assert!(
            !self
                .adapter
                .renderer_data_model_json(&self.runtime, &self.session)
                .to_string()
                .contains(MARKER)
        );
    }
}

#[test]
fn private_field_rejects_initial_values_and_bindings() {
    for v in [json!(MARKER), json!({"@path":"/secret"})] {
        let mut f = Fixture::new();
        let errors = f.create(v);
        assert!(!errors.is_empty());
        assert!(f.runtime.surface_instance(&f.session, "s").is_none());
    }
}

#[test]
fn local_only_masking_selection_and_verified_submit() {
    let mut f = Fixture::new();
    let id = f.mount();
    f.type_text("e");
    f.type_text("\u{301}👩‍💻中");
    f.check(id, 3);
    f.event(ContentEvent::TextCommand(TextEditCommand::DeleteBackward));
    f.check(id, 2);
    f.event(ContentEvent::Commit {
        text: "x".into(),
        replacement: Some(1..2),
    });
    f.event(ContentEvent::TextCommand(TextEditCommand::MoveLeft));
    f.event(ContentEvent::TextCommand(TextEditCommand::DeleteForward));
    f.check(id, 1);
    f.event(ContentEvent::TextCommand(TextEditCommand::SelectAll));
    f.raw(None, 37, MARKER, false);
    f.check(id, MARKER.len());
    for cmd in [
        TextEditCommand::Copy,
        TextEditCommand::Cut,
        TextEditCommand::Undo,
        TextEditCommand::Redo,
        TextEditCommand::Yank,
        TextEditCommand::InsertNewline,
    ] {
        f.event(ContentEvent::TextCommand(cmd))
    }
    f.event(ContentEvent::Preedit {
        text: MARKER.into(),
        selection: 0..0,
        clauses: vec![],
        replacement: None,
    });
    f.event(ContentEvent::Unmark);
    f.event(ContentEvent::Commit {
        text: "x".into(),
        replacement: Some(0..usize::MAX),
    });
    f.type_text("line\nbreak");
    f.type_text(&"x".repeat(4097));
    for action in [
        AccessibilityAction::SetValue(MARKER.into()),
        AccessibilityAction::ReplaceSelectedText(MARKER.into()),
    ] {
        assert!(!format!("{action:?}").contains(MARKER));
        let host = f.runtime.surface_host_mut(&f.session, "s").unwrap();
        assert!(!host.accessibility_action(id, None, action).changed);
    }
    f.raw(Some(ControlKey::Enter), 36, "\r", true);
    assert!(f.sink.0.borrow().is_empty());
    f.check(id, MARKER.len());
    f.submit();
    f.submit();
    f.check(id, 0);
    assert_eq!(
        &*f.sink.0.borrow(),
        &[(
            f.runtime.surface_instance(&f.session, "s").unwrap().clone(),
            id
        )]
    );
}

#[test]
fn private_buffer_cannot_cross_focus_or_surface_generation() {
    let mut f = Fixture::new();
    let old = f.mount();
    f.type_text(MARKER);
    let host = f.runtime.surface_host_mut(&f.session, "s").unwrap();
    host.focus(None, false);
    host.focus(Some(old), true);
    f.check(old, 0);
    f.type_text(MARKER);
    let previous = f.runtime.surface_instance(&f.session, "s").unwrap().clone();
    assert!(
        f.send(json!({"version":"1.0","deleteSurface":{"surfaceId":"s"}}))
            .is_empty()
    );
    let new = f.mount();
    assert_ne!(
        f.runtime.surface_instance(&f.session, "s").unwrap(),
        &previous
    );
    f.submit();
    assert!(f.sink.0.borrow().is_empty());
    f.type_text(MARKER);
    f.submit();
    assert_eq!(
        &*f.sink.0.borrow(),
        &[(
            f.runtime.surface_instance(&f.session, "s").unwrap().clone(),
            new
        )]
    );
}
