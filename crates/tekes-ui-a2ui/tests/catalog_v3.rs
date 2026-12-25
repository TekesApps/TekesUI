//! Version boundaries and independent host media capability.
use serde_json::json;
use std::sync::{Arc, Mutex};
use tekes_ui_a2ui::*;
use tekes_ui_controls::composition::{Button, Component};
use tekes_ui_dynamic::{
    DynamicRuntime, LocalCatalogRegistry, ProtocolAdapter, ResourceQuota, SessionId,
    SurfaceInstanceKey,
};

#[test]
fn v3_is_explicit_and_preserves_older_contracts() {
    let v3 = basic_core_v3_catalog_definition();
    let host = BasicCatalogHostPorts::default();
    let def = validate_catalog_definition(&v3).unwrap();
    let catalog = build_basic_core_v3_catalog(&host).unwrap();
    for name in v3["components"].as_object().unwrap().keys() {
        assert!(catalog.component(name).is_some(), "{name}");
    }
    for prior in [
        basic_core_v1_catalog_definition(),
        basic_core_v2_catalog_definition(),
    ] {
        assert!(prior["components"].get("DateTimeInput").is_none());
        assert_eq!(
            prior["components"]["ChoicePicker"]["allOf"][1]["properties"]["displayStyle"]["enum"],
            json!(["checkbox"])
        );
        assert_eq!(
            prior["components"]["Image"]["properties"]["fit"]["default"],
            "contain"
        );
    }
    let msg=json!({"version":"1.0","createSurface":{"surfaceId":"agenda","catalogId":BASIC_CORE_V3_CATALOG_ID,
        "components":[{"id":"root","component":"Row","children":["a","b"],"justify":"spaceEvenly"},
            {"id":"a","component":"DateTimeInput","enableDate":true,"value":"2026-12-25","weight":1},
            {"id":"b","component":"Image","variant":"avatar","url":"portrait.png","weight":2}]}}).to_string();
    let mut bare = A2uiAdapter::new(A2uiConfig::default());
    assert_eq!(
        bare.decode(msg.clone()).unwrap_err().code(),
        A2uiErrorCode::CatalogNotFound
    );
    bare.register_catalog_metadata(def).unwrap();
    bare.decode(msg).unwrap();
    let caps = build_renderer_capabilities(
        &A2uiConfig::default(),
        &[BASIC_CORE_V3_CATALOG_ID.to_owned()],
        &[v3.clone(), media_catalog_definition()],
        Some(&AgentCapabilities {
            v1_0: AgentCapabilitiesV1 {
                accepts_inline_catalogs: true,
                ..Default::default()
            },
        }),
    )
    .unwrap();
    assert_eq!(caps.v1_0.inline_catalogs.unwrap(), [v3]);
}

type RequestLog = (SurfaceInstanceKey, MediaPlayerKind, String, Option<String>);

#[derive(Debug, Default)]
struct Host(Mutex<Vec<RequestLog>>, Mutex<Vec<UrlBlockedDiagnostic>>);
impl MediaPlayerHost for Host {
    fn url_blocked(
        &self,
        _: &SurfaceInstanceKey,
        _: tekes_ui_controls::composition::ComponentId,
        diagnostic: UrlBlockedDiagnostic,
    ) {
        self.1.lock().unwrap().push(diagnostic);
    }
    fn player(&self, r: MediaPlayerRequest<'_>) -> Option<Box<dyn Component>> {
        self.0.lock().unwrap().push((
            r.surface.clone(),
            r.kind,
            r.url.to_owned(),
            r.poster_url.map(str::to_owned),
        ));
        (r.url == "video.mp4").then(|| Box::new(Button::new("Play")) as Box<dyn Component>)
    }
}

#[test]
fn media_factory_is_opt_in_scoped_and_does_not_receive_blocked_urls() {
    let host = Arc::new(Host::default());
    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(build_basic_core_v3_catalog(&BasicCatalogHostPorts::default()).unwrap())
        .unwrap();
    registry
        .register_catalog(build_media_catalog(host.clone()))
        .unwrap();
    let mut runtime = DynamicRuntime::new(registry, ResourceQuota::default());
    let mut adapter = A2uiAdapter::new(A2uiConfig::default());
    for def in [
        basic_core_v3_catalog_definition(),
        media_catalog_definition(),
    ] {
        adapter
            .register_catalog_metadata(validate_catalog_definition(&def).unwrap())
            .unwrap();
    }
    let create = json!({"version":"1.0","createSurface":{"surfaceId":"media","catalogId":BASIC_CORE_V3_CATALOG_ID,
        "dataModel":{"asset":"file:///denied","poster":"javascript:denied"},
        "components":[{"id":"root","component":"Column","children":["clip","sound"]},
          {"id":"clip","component":"Video","@catalogId":MEDIA_CATALOG_ID,"url":{"@path":"/asset"},"posterUrl":{"@path":"/poster"},"@accessibility":{"label":"Clip"}},
          {"id":"sound","component":"AudioPlayer","@catalogId":MEDIA_CATALOG_ID,"url":"audio.ogg","description":"Demo"}]}});
    let session = SessionId::from("media");
    let mut send = |message: &serde_json::Value| {
        let errors = adapter.process_json(&mut runtime, &session, &message.to_string());
        assert!(errors.is_empty(), "{errors:?}");
    };
    for i in 0..2 {
        send(&create);
        assert_eq!(host.0.lock().unwrap().len(), 2 * i + 1);
        send(
            &json!({"version":"1.0","updateDataModel":{"surfaceId":"media","path":"/asset","value":"video.mp4"}}),
        );
        if i == 0 {
            send(&json!({"version":"1.0","deleteSurface":{"surfaceId":"media"}}));
        }
    }
    let rejected = host.1.lock().unwrap();
    assert_eq!(rejected.len(), 4);
    assert!(rejected.iter().all(|d| d.code == "URL_BLOCKED"));
    assert!(!format!("{rejected:?}").contains("denied"));
    let calls = host.0.lock().unwrap();
    assert_eq!(calls.len(), 4);
    assert_ne!(calls[0].0.generation, calls[2].0.generation);
    assert_eq!(
        (calls[0].1, calls[0].2.as_str()),
        (MediaPlayerKind::Audio, "audio.ogg")
    );
    assert_eq!(
        (calls[1].1, calls[1].2.as_str(), calls[1].3.as_deref()),
        (MediaPlayerKind::Video, "video.mp4", None)
    );
    let names: Vec<_> = runtime
        .surface_host(&session, "media")
        .unwrap()
        .semantics()
        .into_iter()
        .map(|node| node.semantics.name)
        .collect();
    assert!(names.iter().any(|name| name == "Clip"), "{names:?}");
    assert!(names.iter().any(|name| name == "音频不可用"), "{names:?}");
}
