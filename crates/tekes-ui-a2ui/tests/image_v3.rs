//! Image API, policy boundaries and opt-in renderer acceptance for Basic Core v3.
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tekes_ui_a2ui::{
    A2uiConfig, A2uiImageWidget, BASIC_CORE_V1_CATALOG_ID as V1, BASIC_CORE_V2_CATALOG_ID as V2,
    BASIC_CORE_V3_CATALOG_ID as V3, BasicCatalogHostPorts, BasicCoreAssembly, BitmapAssetProvider,
    BitmapMediaOutcome, SessionBoundBitmapStore, assemble_basic_core_v1, assemble_basic_core_v2,
    assemble_basic_core_v3,
};
use tekes_ui_controls::composition::{ImageFit, ImageLoadStatus, ImageObjectFit};
use tekes_ui_controls::{ButtonTextAlign, ButtonTextRenderer};
use tekes_ui_dynamic::{NodeKey, ResourceQuota, SessionId, SurfaceInstanceKey};
use tekes_ui_render::Renderer;
use tekes_ui_scene::{CornerRadii, GlyphAtlas, Primitive, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

const URL: &str = "https://example.com/avatar.png";

#[derive(Debug, Clone, Default)]
struct Store(Arc<Mutex<SessionBoundBitmapStore>>);

impl BitmapAssetProvider for Store {
    fn request_bitmap(&mut self, surface: &SurfaceInstanceKey, url: &str) -> BitmapMediaOutcome {
        self.0.lock().unwrap().request_bitmap(surface, url)
    }
}

fn setup(store: &Store) -> BasicCoreAssembly {
    let ports = BasicCatalogHostPorts {
        bitmap_provider: Some(Arc::new(Mutex::new(Box::new(store.clone())))),
        ..Default::default()
    };
    assemble_basic_core_v3(A2uiConfig::default(), ResourceQuota::default(), ports).unwrap()
}

fn session() -> SessionId {
    SessionId::from("images")
}

fn send(asm: &mut BasicCoreAssembly, msg: Value) {
    let replies = asm
        .adapter
        .process_json(&mut asm.runtime, &session(), &msg.to_string());
    assert!(replies.is_empty(), "{replies:?}");
}

fn create(asm: &mut BasicCoreAssembly) {
    send(
        asm,
        json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":V3,
        "components":[{"id":"root","component":"Column","align":"stretch","children":["photo"]}]}}),
    );
}

fn update(asm: &mut BasicCoreAssembly, url: &str, variant: &str, fit: Option<&str>) {
    let mut node = json!({"id":"photo","component":"Image","variant":variant,"url":url,"description":"Portrait"});
    if let Some(fit) = fit {
        node["fit"] = json!(fit);
    }
    send(
        asm,
        json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[node]}}),
    );
}

fn photo(asm: &BasicCoreAssembly) -> &tekes_ui_controls::composition::Content {
    let id = asm
        .runtime
        .node_component_id(&session(), "s", &NodeKey::from("photo"))
        .unwrap();
    asm.runtime
        .surface_host(&session(), "s")
        .unwrap()
        .get(id)
        .unwrap()
}

fn image(asm: &BasicCoreAssembly) -> &A2uiImageWidget {
    photo(asm).component().unwrap()
}

fn avatar_bounds(asm: &BasicCoreAssembly) -> Rect {
    let frame = photo(asm).frame();
    let side = frame.size.width.min(frame.size.height);
    assert_eq!(
        side, 48.,
        "avatar should retain its 48 pt extent: {frame:?}"
    );
    Rect::new(
        frame.origin.x + (frame.size.width - side) * 0.5,
        frame.origin.y + (frame.size.height - side) * 0.5,
        side,
        side,
    )
}

struct Text;
impl ButtonTextRenderer for Text {
    fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
        Size::new(0., 0.)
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

fn render(asm: &mut BasicCoreAssembly, theme: Theme) -> Scene {
    let mut scene = Scene::new();
    let frame = Rect::new(0., 0., 80., 48.);
    asm.runtime
        .render_surface(
            &session(),
            "s",
            &mut scene,
            &mut Text,
            frame,
            frame,
            Palette::from(theme),
        )
        .unwrap();
    assert_eq!(scene.composition_error(), None);
    scene
}

#[test]
fn legacy_catalogs_keep_contain_default_and_reject_new_modes() {
    for (id, assemble) in [
        (V1, assemble_basic_core_v1 as fn(_, _, _) -> _),
        (V2, assemble_basic_core_v2),
    ] {
        let mut asm = assemble(
            A2uiConfig::default(),
            ResourceQuota::default(),
            BasicCatalogHostPorts::default(),
        )
        .unwrap();
        send(
            &mut asm,
            json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":id,
            "components":[{"id":"root","component":"Column","children":["photo"]},
                          {"id":"photo","component":"Image","url":URL}]}}),
        );
        // Preserve the original exhaustive match surface.
        match image(&asm).fit() {
            ImageFit::Contain => {}
            ImageFit::Cover => panic!("unexpected legacy default"),
        }
        for (key, value) in [
            ("fit", "fill"),
            ("fit", "none"),
            ("fit", "scaleDown"),
            ("variant", "avatar"),
        ] {
            let mut node = json!({"id":"photo","component":"Image","url":URL});
            node[key] = json!(value);
            let msg =
                json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[node]}});
            let replies = asm
                .adapter
                .process_json(&mut asm.runtime, &session(), &msg.to_string());
            assert_eq!(replies.len(), 1);
            assert!(replies[0].contains("VALIDATION_FAILED"));
            assert_eq!(image(&asm).object_fit(), ImageObjectFit::Contain);
        }
    }
}

#[test]
fn v3_updates_all_fits_and_blocks_untrusted_urls_before_host_requests() {
    let store = Store::default();
    let mut asm = setup(&store);
    create(&mut asm);
    for (fit, expected) in [
        (None, ImageObjectFit::Fill),
        (Some("cover"), ImageObjectFit::Cover),
        (Some("none"), ImageObjectFit::None),
        (Some("contain"), ImageObjectFit::Contain),
        (Some("scaleDown"), ImageObjectFit::ScaleDown),
        (Some("fill"), ImageObjectFit::Fill),
    ] {
        update(&mut asm, URL, "avatar", fit);
        assert_eq!(image(&asm).object_fit(), expected);
        assert_eq!(
            image(&asm).image_content().status(),
            ImageLoadStatus::Missing
        );
    }
    let count = store.0.lock().unwrap().request_count();
    assert!(count > 0);
    update(&mut asm, "file:///tmp/portrait.png", "avatar", None);
    assert!(image(&asm).is_blocked());
    assert_eq!(store.0.lock().unwrap().request_count(), count);
    for theme in Theme::ALL {
        let scene = render(&mut asm, theme);
        let bounds = avatar_bounds(&asm);
        assert!(
            scene
                .primitives()
                .iter()
                .any(|p| matches!(p,Primitive::Quad(q)
            if q.rect == bounds && q.corner_radii == CornerRadii::uniform(24.) && q.border_width > 0.)),
            "missing circular placeholder at {bounds:?}, {theme:?}: {scene:?}"
        );
        assert!(
            !scene
                .primitives()
                .iter()
                .any(|p| matches!(p, Primitive::ControlledTransformedImage { .. }))
        );
    }
}

#[test]
#[ignore = "requires the coordinator's headless GPU window"]
fn avatar_pixels_respect_object_fit_circle_and_lease_generation() {
    let mut renderer = Renderer::new_headless().unwrap();
    let lease = renderer
        .register_bitmap_image(&[255, 0, 0, 255, 255, 0, 0, 255], 2, 1)
        .unwrap();
    let store = Store::default();
    let mut asm = setup(&store);
    create(&mut asm);
    let generation = asm
        .runtime
        .surface_instance(&session(), "s")
        .unwrap()
        .generation;
    store.0.lock().unwrap().insert(
        session(),
        "s",
        generation,
        URL,
        lease.clone(),
        Size::new(32., 16.),
    );
    for (fit, w, h) in [
        ("fill", 48., 48.),
        ("cover", 48., 48.),
        ("contain", 48., 24.),
        ("none", 32., 16.),
        ("scaleDown", 32., 16.),
    ] {
        update(&mut asm, URL, "avatar", Some(fit));
        let scene = render(&mut asm, Theme::LIGHT);
        let bounds = avatar_bounds(&asm);
        let rect = Rect::new(
            bounds.center().x - w * 0.5,
            bounds.center().y - h * 0.5,
            w,
            h,
        );
        let quad = scene
            .primitives()
            .iter()
            .find_map(|p| match p {
                Primitive::ControlledTransformedImage { quad, .. } => Some(quad),
                _ => None,
            })
            .unwrap();
        assert_eq!(quad.quad.rect, rect, "{fit}");
        let uv = if fit == "cover" {
            Rect::new(0.25, 0., 0.5, 1.)
        } else {
            Rect::new(0., 0., 1., 1.)
        };
        assert_eq!(quad.uv, uv, "{fit}");
        for scale in [1_u32, 2] {
            let width = 80 * scale;
            let pixels = renderer
                .render_to_rgba8(
                    &scene,
                    &mut GlyphAtlas::default(),
                    (width, 48 * scale),
                    scale as f32,
                    Rgba::gray(0.),
                )
                .unwrap();
            let red = |x: u32, y: u32| {
                let px = ((bounds.origin.x + x as f32) * scale as f32) as u32;
                let py = ((bounds.origin.y + y as f32) * scale as f32) as u32;
                pixels[((py * width + px) * 4) as usize] > 240
            };
            assert!(red(24, 24), "{fit} center");
            assert!(!red(2, 2) && !red(45, 45), "{fit} corners");
            assert_eq!(
                red(24, 5),
                matches!(fit, "cover" | "fill"),
                "{fit} vertical"
            );
            assert_eq!(
                red(3, 24),
                !matches!(fit, "none" | "scaleDown"),
                "{fit} horizontal"
            );
        }
    }
    update(&mut asm, URL, "mediumFeature", Some("fill"));
    let scene = render(&mut asm, Theme::LIGHT);
    assert!(
        !scene
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::PushShapeClip(_)))
    );
    assert!(scene.primitives().iter().any(|p| matches!(p,Primitive::ControlledTransformedImage {quad,..} if quad.quad.rect == photo(&asm).frame())));
    send(
        &mut asm,
        json!({"version":"1.0","deleteSurface":{"surfaceId":"s"}}),
    );
    create(&mut asm);
    update(&mut asm, URL, "avatar", None);
    let current = asm
        .runtime
        .surface_instance(&session(), "s")
        .unwrap()
        .generation;
    assert_ne!(current, generation);
    assert_eq!(
        image(&asm).image_content().status(),
        ImageLoadStatus::Missing
    );
    assert!(
        !render(&mut asm, Theme::LIGHT)
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::ControlledTransformedImage { .. }))
    );

    // Even after eviction, an old completion can race the new instance's request.
    let requests = {
        let mut cache = store.0.lock().unwrap();
        cache.remove_surface(&session(), "s", generation);
        cache.insert(session(), "s", generation, URL, lease, Size::new(32., 16.));
        cache.request_count()
    };
    update(&mut asm, URL, "avatar", Some("cover"));
    assert!(store.0.lock().unwrap().request_count() > requests);
    assert_eq!(
        image(&asm).image_content().status(),
        ImageLoadStatus::Missing
    );
    assert!(
        !render(&mut asm, Theme::LIGHT)
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::ControlledTransformedImage { .. }))
    );

    // The same URL in the current generation must produce green, never stale red.
    let green = renderer
        .register_bitmap_image(&[0, 255, 0, 255], 1, 1)
        .unwrap();
    store
        .0
        .lock()
        .unwrap()
        .insert(session(), "s", current, URL, green, Size::new(16., 16.));
    update(&mut asm, URL, "avatar", Some("fill"));
    assert_eq!(image(&asm).image_content().status(), ImageLoadStatus::Ready);
    let scene = render(&mut asm, Theme::LIGHT);
    let pixels = renderer
        .render_to_rgba8(
            &scene,
            &mut GlyphAtlas::default(),
            (80, 48),
            1.,
            Rgba::gray(0.),
        )
        .unwrap();
    let center = avatar_bounds(&asm).center();
    let offset = (center.y as usize * 80 + center.x as usize) * 4;
    assert!(pixels[offset] < 15 && pixels[offset + 1] > 240);
}
