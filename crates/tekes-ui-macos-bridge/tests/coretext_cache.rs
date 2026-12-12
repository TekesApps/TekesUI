#![cfg(target_os = "macos")]

use std::{rc::Rc, time::Duration};
use tekes_ui_controls::TextSurfaceHost;
use tekes_ui_macos_bridge::coretext_host::CoreTextHost;
use tekes_ui_tokens::proposal::TextRole;

#[test]
fn cross_frame_cache_reuses_layouts_across_begin_frame_and_invalidates_on_set_body_size() {
    let mut host = CoreTextHost::new().with_diagnostic(true);
    assert!(!host.has_frame_paragraphs());

    host.begin_frame(Duration::from_millis(0), false);
    let (p1, w1) = host.paragraph_layout("Hello CoreText cache", TextRole::UiBody, 240.);
    let s1 = host.shape_surface("Surface paragraph", TextRole::UiBody, Some(240.));
    let stats1 = host.paragraph_layout_diagnostic().unwrap();
    assert_eq!(stats1.requests, 1);
    assert_eq!(stats1.hits, 0);
    assert_eq!(stats1.misses, 1);
    assert_eq!(host.frame_paragraph_count(), Some(1));

    // Second frame: per-frame diagnostic resets, but cached paragraphs/surfaces survive.
    host.begin_frame(Duration::from_millis(500), false);
    let stats_reset = host.paragraph_layout_diagnostic().unwrap();
    assert_eq!(stats_reset.requests, 0);
    assert_eq!(stats_reset.hits, 0);
    assert_eq!(stats_reset.misses, 0);

    let (p2, w2) = host.paragraph_layout("Hello CoreText cache", TextRole::UiBody, 240.);
    let s2 = host.shape_surface("Surface paragraph", TextRole::UiBody, Some(240.));
    assert!(Rc::ptr_eq(&p1, &p2));
    assert_eq!(w1, w2);
    assert!(Rc::ptr_eq(&s1, &s2));

    let stats2 = host.paragraph_layout_diagnostic().unwrap();
    assert_eq!(stats2.requests, 1);
    assert_eq!(stats2.hits, 1);
    assert_eq!(stats2.misses, 0);
    assert_eq!(stats2.prepare_count, 0);
    assert_eq!(stats2.natural_count, 0);
    assert_eq!(stats2.bounded_count, 0);
    assert_eq!(host.frame_paragraph_count(), Some(1));

    // Changing body size invalidates the cache and forces fresh shaping.
    let base_size = TextRole::UiBody.style().size;
    assert!(host.set_body_size(base_size + 6.));
    assert_eq!(host.frame_paragraph_count(), Some(0));

    let (p3, _) = host.paragraph_layout("Hello CoreText cache", TextRole::UiBody, 240.);
    let s3 = host.shape_surface("Surface paragraph", TextRole::UiBody, Some(240.));
    assert!(!Rc::ptr_eq(&p1, &p3));
    assert!(p3.height > p1.height);
    assert!(!Rc::ptr_eq(&s1, &s3));
    assert!(s3.height > s1.height);
    let stats3 = host.paragraph_layout_diagnostic().unwrap();
    assert_eq!(stats3.misses, 1);
}

#[test]
fn cross_frame_cache_is_bounded_and_evicts_lru_entries() {
    let mut host = CoreTextHost::new().with_diagnostic(true);
    host.begin_frame(Duration::ZERO, false);

    let (first, _) = host.paragraph_layout("entry-0", TextRole::UiBody, 200.);
    for i in 1..2050 {
        let label = format!("entry-{i}");
        let _ = host.paragraph_layout(&label, TextRole::UiBody, 200.);
    }
    assert_eq!(host.frame_paragraph_count(), Some(2048));

    // entry-0 should have been evicted as LRU when 2050 distinct entries were inserted.
    host.begin_frame(Duration::from_millis(16), false);
    let (re_shaped, _) = host.paragraph_layout("entry-0", TextRole::UiBody, 200.);
    assert!(!Rc::ptr_eq(&first, &re_shaped));
    assert_eq!(host.paragraph_layout_diagnostic().unwrap().misses, 1);

    // Recent entry (entry-2049) remains cached.
    let _ = host.paragraph_layout("entry-2049", TextRole::UiBody, 200.);
    assert_eq!(host.paragraph_layout_diagnostic().unwrap().hits, 1);
    assert_eq!(host.frame_paragraph_count(), Some(2048));
}
