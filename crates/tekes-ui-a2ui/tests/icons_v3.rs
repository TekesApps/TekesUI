//! Verify the optional pack through both the native adapter and the renderer.
use serde_json::json;
use std::collections::BTreeSet;
use tekes_ui_a2ui::{
    BASIC_CORE_V3_CATALOG_ID, BASIC_ICON_GAPS, BASIC_V3_ICON_EXTENSIONS, OFFICIAL_BASIC_ICON_NAMES,
    assemble_basic_core_v3, map_basic_icon_name, map_basic_v3_icon_name,
};
use tekes_ui_controls::composition::{IconContent, SvgIconCache};
use tekes_ui_controls::layout_view::IconRenderer;
use tekes_ui_dynamic::{NodeKey, SessionId};
use tekes_ui_icons::Glyph;
use tekes_ui_render::Renderer;
use tekes_ui_scene::{GlyphAtlas, ImageQuad, Rect, Scene};
use tekes_ui_tokens::{Palette, Rgba, Theme};

#[test]
fn v3_adds_sixteen_distinct_glyphs_without_shadowing_legacy_artwork() {
    assert_eq!(BASIC_ICON_GAPS.len(), 16);
    assert_eq!(BASIC_V3_ICON_EXTENSIONS.len(), 16);
    let mut names = BTreeSet::new();
    let mut artwork = BTreeSet::new();
    for name in OFFICIAL_BASIC_ICON_NAMES {
        let old = map_basic_icon_name(name);
        let current = map_basic_v3_icon_name(name);
        assert!(!current.is_gap(), "{name}");
        let glyph = Glyph::resolve_with_extensions(
            current.canonical_glyph_name(),
            BASIC_V3_ICON_EXTENSIONS,
        )
        .unwrap();
        if old.is_gap() {
            assert!(Glyph::named(glyph.name).is_none());
            assert!(names.insert(glyph.name) && artwork.insert(glyph.svg));
            assert!(glyph.svg.contains("currentColor") && glyph.svg.contains("0 0 24 24"));
        } else {
            assert_eq!(old, current);
        }
    }
    assert_eq!(names.len(), 16);
    assert!(map_basic_v3_icon_name("notAnIcon").is_gap());
}

#[test]
fn mounted_icons_switch_between_extension_and_core_glyphs() {
    let mut asm =
        assemble_basic_core_v3(Default::default(), Default::default(), Default::default()).unwrap();
    let session = SessionId::from("icons");
    let create = json!({"version":"1.0","createSurface":{"surfaceId":"s","catalogId":BASIC_CORE_V3_CATALOG_ID}});
    assert!(
        asm.adapter
            .process_json(&mut asm.runtime, &session, &create.to_string())
            .is_empty()
    );
    let mut mount = None;
    for name in BASIC_ICON_GAPS
        .iter()
        .map(|entry| entry.0)
        .chain(["search", "camera"])
    {
        let msg = json!({"version":"1.0","updateComponents":{"surfaceId":"s","components":[{"id":"root","component":"Icon","name":name}]}});
        let out = asm
            .adapter
            .process_json(&mut asm.runtime, &session, &msg.to_string());
        assert!(out.is_empty(), "{out:?}");
        let id = asm
            .runtime
            .node_component_id(&session, "s", &NodeKey::from("root"))
            .unwrap();
        let content = asm
            .runtime
            .surface_host(&session, "s")
            .unwrap()
            .get(id)
            .unwrap();
        assert_eq!(
            *mount.get_or_insert(content.mount_identity()),
            content.mount_identity()
        );
        let glyph = content.component::<IconContent>().unwrap().glyph();
        assert_eq!(
            glyph.name,
            map_basic_v3_icon_name(name).canonical_glyph_name()
        );
    }
}

#[test]
#[ignore = "requires the coordinator's headless GPU window"]
fn extension_artwork_rasterizes_distinct_masks_at_all_icon_sizes() {
    let mut renderer = Renderer::new_headless().unwrap();
    let mut cache = SvgIconCache::default().with_extensions(BASIC_V3_ICON_EXTENSIONS.to_vec());
    let mut atlas = GlyphAtlas::default();
    for theme in Theme::ALL {
        let tint = Palette::from(theme).color("primary-text").unwrap();
        for size in [12_u32, 16, 24] {
            for scale in [1_u32, 2] {
                let mut scene = Scene::new();
                let mut service = cache.renderer(&mut renderer, scale as f32);
                for (idx, glyph) in BASIC_V3_ICON_EXTENSIONS.iter().enumerate() {
                    let image = service
                        .prepare_icon(glyph.name, size as f32, scale as f32, tint)
                        .unwrap();
                    scene.push_image(ImageQuad {
                        rect: Rect::new(idx as f32 * size as f32, 0., size as f32, size as f32),
                        image: image.id(),
                        opacity: 1.,
                    });
                }
                let side = size * scale;
                let pixels = renderer
                    .render_to_rgba8(
                        &scene,
                        &mut atlas,
                        (side * 16, side),
                        scale as f32,
                        Rgba::new(0., 0., 0., 0.),
                    )
                    .unwrap();
                let mut masks = BTreeSet::new();
                for (idx, glyph) in BASIC_V3_ICON_EXTENSIONS.iter().enumerate() {
                    let stride = side as usize * 4;
                    let mask: Vec<_> = pixels
                        .chunks_exact(stride * 16)
                        .flat_map(|row| {
                            row[idx * stride..(idx + 1) * stride]
                                .chunks_exact(4)
                                .map(|p| p[3])
                        })
                        .collect();
                    assert!(
                        mask.iter().any(|&a| a > 64),
                        "empty {} at {size}pt {scale}x",
                        glyph.name
                    );
                    assert!(
                        masks.insert(mask),
                        "duplicate {} at {size}pt {scale}x",
                        glyph.name
                    );
                }
            }
        }
    }
}
