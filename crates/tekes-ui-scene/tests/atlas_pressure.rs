//! Long-lived windows can encounter many font/scale combinations without ever
//! allocating an atlas page. Run separately to measure peak process RSS.
use tekes_ui_scene::{FontKey, GlyphAtlas, GlyphKey};

#[test]
#[ignore = "diagnostic stress workload; measure in a dedicated process"]
fn missing_glyph_pressure() {
    let mut atlas = GlyphAtlas::default();
    for font in 0..1024 {
        atlas.begin_frame();
        for glyph in 0..1024 {
            let key = GlyphKey::new(FontKey(font), glyph, 2000);
            assert_eq!(atlas.get_or_insert_with(key, || None), None);
            assert_eq!(
                atlas.get_or_insert_with(key, || panic!("immediate miss")),
                None
            );
        }
    }
    assert_eq!(atlas.page_count(), 0);
    assert_eq!(atlas.stats().hits, 1_048_576);
    assert_eq!(atlas.stats().misses, 1_048_576);
    std::hint::black_box(&atlas);
}
