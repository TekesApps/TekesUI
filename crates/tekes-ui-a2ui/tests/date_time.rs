//! #573. Exercise native date/time editing through the strict v3 adapter.
use serde_json::{Value, json};
use std::rc::Rc;
use tekes_ui_a2ui::{BASIC_CORE_V3_CATALOG_ID, BasicCoreAssembly, assemble_basic_core_v3};
use tekes_ui_controls::composition::{ComponentId, ContentEvent, ContentSemantics};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{NodeKey, SessionId};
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

struct Fixture {
    asm: BasicCoreAssembly,
    session: SessionId,
}

impl Fixture {
    fn mount(mut node: Value, data: Value) -> Self {
        let mut fixture = Self {
            asm: assemble_basic_core_v3(Default::default(), Default::default(), Default::default())
                .unwrap(),
            session: SessionId::from("date-time"),
        };
        node["id"] = json!("root");
        node["component"] = json!("DateTimeInput");
        let output = fixture.send(json!({"version":"1.0","createSurface":{
            "surfaceId":"s", "catalogId":BASIC_CORE_V3_CATALOG_ID,
            "sendDataModel":true, "dataModel":data, "components":[node]
        }}));
        assert!(output.is_empty(), "{output:?}");
        fixture
    }

    fn send(&mut self, message: Value) -> Vec<String> {
        self.asm
            .adapter
            .process_json(&mut self.asm.runtime, &self.session, &message.to_string())
    }

    fn id(&self) -> ComponentId {
        self.asm
            .runtime
            .node_component_id(&self.session, "s", &NodeKey::from("root"))
            .unwrap()
    }

    fn render(&mut self) -> ContentSemantics {
        let frame = Rect::new(0., 0., 520., 160.);
        for theme in Theme::ALL {
            self.asm
                .runtime
                .render_surface(
                    &self.session,
                    "s",
                    &mut Scene::new(),
                    &mut CpuTextHost,
                    frame,
                    frame,
                    Palette::from(theme),
                )
                .unwrap();
        }
        self.asm
            .runtime
            .surface_host(&self.session, "s")
            .unwrap()
            .semantics()
            .into_iter()
            .find(|node| node.id == self.id())
            .unwrap()
            .semantics
    }

    fn focus(&mut self) -> bool {
        let id = self.id();
        let host = self
            .asm
            .runtime
            .surface_host_mut(&self.session, "s")
            .unwrap();
        host.set_window_active(true);
        host.focus(Some(id), true)
    }

    fn event(&mut self, event: ContentEvent) {
        let output =
            self.asm
                .adapter
                .dispatch_event_json(&mut self.asm.runtime, &self.session, "s", &event);
        assert!(output.is_empty(), "{output:?}");
    }

    fn value(&self) -> Value {
        self.asm
            .adapter
            .renderer_data_model_json(&self.asm.runtime, &self.session)["surfaces"]["s"]["when"]
            .clone()
    }

    fn change_literal(&mut self, value: &str) {
        let output = self.send(
            json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[
                {"id":"root","component":"DateTimeInput","enableTime":true,"value":value}
            ]}}),
        );
        assert!(output.is_empty(), "{output:?}");
    }
}

#[test]
fn date_time_valid_commits_only_and_dynamic_limits() {
    let mut ui = Fixture::mount(
        json!({
            "enableDate":true, "label":"预约日期", "value":{"@path":"/when"},
            "min":"2024-02-01", "max":{"@path":"/latest"},
            "@checks":[{"condition":{"@call":"required","args":{"value":{"@path":"/when"}}},"message":"请选择日期"}]
        }),
        json!({"when":"","latest":"2024-02-29"}),
    );
    let id = ui.id();
    let initial = ui.render();
    assert_eq!(initial.name, "预约日期");
    assert_eq!(initial.description.as_deref(), Some("请选择日期"));
    assert!(initial.invalid && !initial.disabled);
    assert!(ui.focus());
    let mut len = 0;
    for (text, valid) in [
        ("2024-02-", false),
        ("2024-02-30", false),
        ("2024-03-01", false),
        ("2024-02-29", true),
    ] {
        ui.event(ContentEvent::Commit {
            text: text.to_owned(),
            replacement: Some(0..len),
        });
        len = text.len();
        let state = ui.render();
        assert_eq!(state.value.as_deref(), Some(text));
        assert_eq!(state.invalid, !valid);
        assert_eq!(ui.value(), if valid { text } else { "" });
    }
    assert!(ui.send(json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/latest","value":"2024-02-28"}})).is_empty());
    assert!(ui.render().invalid);
    assert_eq!(ui.id(), id);
    assert!(!ui.send(json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/latest","value":"2024-01-01"}})).is_empty());
    assert_eq!(ui.value(), "2024-02-29");
    assert!(ui.send(json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/when","value":"2024-02-01"}})).is_empty());
    let state = ui.render();
    assert!(!state.invalid);
    assert_eq!(state.value.as_deref(), Some("2024-02-01"));
}

#[test]
fn date_time_defaults_and_offset_comparison() {
    let mut disabled = Fixture::mount(json!({"value":""}), json!({}));
    assert!(disabled.render().disabled);
    assert!(!disabled.focus());
    let mut ui = Fixture::mount(
        json!({
            "enableDate":true, "enableTime":true, "value":{"@path":"/when"},
            "min":"2025-12-31T23:30:00.01Z","max":"2026-01-01T00:00:00Z",
            "@accessibility":{"label":"出发时间","description":"包含时区"}
        }),
        json!({"when":"2026-01-01T07:30:00.010+08:00"}),
    );
    let state = ui.render();
    assert_eq!(state.name, "出发时间");
    assert!(!state.invalid);
    for (text, valid) in [
        ("2025-12-31T23:30:00.009Z", false),
        ("2026-01-01T00:00Z", true),
        ("2026-01-01T08:00:00.001+08:00", false),
        ("2026-01-01T00:00", false),
        ("2026-01-01T00:00:00+24:00", false),
    ] {
        assert!(ui.send(json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/when","value":text}})).is_empty());
        assert_eq!(ui.render().invalid, !valid, "{text}");
    }
}

#[test]
fn date_time_literal_updates_defer_preedit_and_keep_local_edits() {
    let mut ui = Fixture::mount(json!({"enableTime":true,"value":"09:15"}), json!({}));
    assert!(!ui.render().invalid);
    let id = ui.id();
    assert!(ui.focus());
    ui.event(ContentEvent::Preedit {
        text: "ni".to_owned(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    ui.change_literal("11:00");
    ui.change_literal("11:30");
    assert_ne!(ui.render().value.as_deref(), Some("11:30"));
    ui.event(ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert_eq!(ui.render().value.as_deref(), Some("11:30"));
    ui.event(ContentEvent::Commit {
        text: "25:00".into(),
        replacement: Some(0..5),
    });
    ui.change_literal("12:00");
    let state = ui.render();
    assert_eq!(state.value.as_deref(), Some("25:00"));
    assert!(state.invalid);
    assert_eq!(ui.id(), id);
}

#[test]
fn date_time_bound_preedit_defers_remote_patch_until_cancelled() {
    let mut ui = Fixture::mount(
        json!({"enableTime":true, "value":{"@path":"/when"}, "min":"08:00", "max":"18:00"}),
        json!({"when":"09:30"}),
    );
    assert!(!ui.render().invalid);
    assert!(ui.focus());
    let id = ui.id();
    ui.event(ContentEvent::Preedit {
        text: "ni".to_owned(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    assert!(ui.send(json!({"version":"1.0","updateDataModel":{"surfaceId":"s","path":"/when","value":"16:45"}})).is_empty());
    assert_ne!(ui.render().value.as_deref(), Some("16:45"));
    ui.event(ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert_eq!(ui.render().value.as_deref(), Some("16:45"));
    assert_eq!(ui.id(), id);
    ui.event(ContentEvent::Commit {
        text: "18:01".into(),
        replacement: Some(0..5),
    });
    assert!(ui.render().invalid);
    assert_eq!(ui.value(), "16:45");
    ui.event(ContentEvent::Commit {
        text: "18:00".into(),
        replacement: Some(0..5),
    });
    assert_eq!(ui.value(), "18:00");
}
