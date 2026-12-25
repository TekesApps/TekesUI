//! A host can drain events now and encode them after more inbound mutations.
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2uiErrorCode, BASIC_CORE_V1_CATALOG_ID as ID, BasicCoreAssembly, assemble_basic_core_v1,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, composition::ContentEvent,
};
use tekes_ui_dynamic::{
    DynamicOutboundEvent as Event, ProtocolAdapter, RecordingSink, RuntimeError, RuntimeErrorKind,
    SessionId, SurfaceInstanceKey,
};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct Text;
impl ButtonTextRenderer for Text {
    fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
        Size::new(32., 18.)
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

fn assembly() -> BasicCoreAssembly {
    assemble_basic_core_v1(Default::default(), Default::default(), Default::default()).unwrap()
}

fn create() -> String {
    json!({"version":"1.0","createSurface":{"surfaceId":"form","catalogId":ID,
        "components":[
            {"id":"root","component":"Button","child":"label","action":{"event":{"name":"send"}}},
            {"id":"label","component":"Text","text":"Send"}
        ]
    }})
    .to_string()
}

fn press(asm: &mut BasicCoreAssembly, session: &SessionId) -> Event {
    let rt = &mut asm.runtime;
    let frame = Rect::new(0., 0., 320., 80.);
    rt.render_surface(
        session,
        "form",
        &mut Scene::new(),
        &mut Text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let id = rt
        .node_component_id(session, "form", &"root".into())
        .unwrap();
    assert!(
        rt.surface_host_mut(session, "form")
            .unwrap()
            .focus(Some(id), true)
    );
    let mut sink = RecordingSink::default();
    for down in [true, false] {
        rt.dispatch_event(
            session,
            "form",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down,
            },
            &mut sink,
        )
        .unwrap();
    }
    sink.events
        .into_iter()
        .find(|ev| matches!(ev, Event::UserAction { .. }))
        .unwrap()
}

fn rpc(surface: &SurfaceInstanceKey) -> Event {
    Event::RemoteFunctionCall {
        surface: surface.clone(),
        call_id: "probe".into(),
        catalog_id: ID.into(),
        function_name: "remoteLookup".into(),
        args: Default::default(),
    }
}

fn failures(session: &SessionId, surface: Option<SurfaceInstanceKey>) -> [Event; 2] {
    let error =
        RuntimeError::new(RuntimeErrorKind::UnknownSurface, "unknown surface").with_surface("form");
    [
        Event::LocalFunctionResponse {
            session_id: session.clone(),
            surface: surface.clone(),
            call_id: "probe".into(),
            outcome: Err(error.clone()),
        },
        Event::RuntimeError {
            session_id: session.clone(),
            surface,
            error,
        },
    ]
}

fn reject(asm: &mut BasicCoreAssembly, ev: Event) {
    assert_eq!(
        asm.adapter.encode(ev).unwrap_err().code(),
        A2uiErrorCode::IntegrityError
    );
}

#[test]
fn buffered_events_require_the_live_instance_even_after_the_last_surface_is_deleted() {
    let mut asm = assembly();
    let session = SessionId::from("first");
    let other = SessionId::from("second");
    let mount = |asm: &mut BasicCoreAssembly, session: &SessionId| {
        let out = asm
            .adapter
            .process_json(&mut asm.runtime, session, &create());
        assert!(out.is_empty(), "{out:?}");
        asm.runtime
            .surface_instance(session, "form")
            .unwrap()
            .clone()
    };
    let old = mount(&mut asm, &session);
    let mut events = vec![press(&mut asm, &session), rpc(&old)];
    events.extend(failures(&session, Some(old.clone())));
    for ev in &events {
        asm.adapter.encode(ev.clone()).unwrap();
    }
    let delete = json!({"version":"1.0","deleteSurface":{"surfaceId":"form"}});
    assert!(
        asm.adapter
            .process_json(&mut asm.runtime, &session, &delete.to_string())
            .is_empty()
    );
    for ev in &events {
        reject(&mut asm, ev.clone());
    }
    let current = mount(&mut asm, &session);
    assert_ne!(old.generation, current.generation);
    let second = mount(&mut asm, &other);
    for ev in events {
        reject(&mut asm, ev);
    }
    let action = press(&mut asm, &session);
    let mut wrong = action.clone();
    if let Event::UserAction { surface, .. } = &mut wrong {
        surface.session_id = other.clone();
    }
    reject(&mut asm, wrong);
    reject(
        &mut asm,
        rpc(&SurfaceInstanceKey {
            session_id: other.clone(),
            ..current.clone()
        }),
    );
    for ev in failures(&other, Some(current.clone())) {
        reject(&mut asm, ev);
    }
    let frame: Value = serde_json::from_str(&asm.adapter.encode(action).unwrap()).unwrap();
    assert_eq!(frame["action"]["name"], "send");
    for instance in [current, second] {
        let frame: Value =
            serde_json::from_str(&asm.adapter.encode(rpc(&instance)).unwrap()).unwrap();
        assert_eq!(frame["callAgentFunction"]["surfaceId"], "form");
    }
    for ev in failures(&session, None) {
        let frame: Value = serde_json::from_str(&asm.adapter.encode(ev).unwrap()).unwrap();
        assert!(
            frame["error"].is_object() || frame["rendererFunctionResponse"]["error"].is_object(),
            "{frame}"
        );
    }
}

#[test]
fn stateless_adapters_can_encode_independently_applied_events() {
    let session = SessionId::from("independent");
    for generic in [true, false] {
        let mut asm = assembly();
        if generic {
            asm.runtime
                .apply_with_adapter(&session, &mut asm.adapter, create())
                .unwrap();
        } else {
            let mutation = asm.adapter.decode(create()).unwrap();
            asm.runtime
                .apply_mutation(&session, mutation, &mut RecordingSink::default())
                .unwrap();
        }
        let action = press(&mut asm, &session);
        asm.adapter.encode(action).unwrap();
        let instance = asm
            .runtime
            .surface_instance(&session, "form")
            .unwrap()
            .clone();
        asm.adapter.encode(rpc(&instance)).unwrap();
    }
}
