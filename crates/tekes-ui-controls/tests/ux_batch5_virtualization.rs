use tekes_ui_controls::virtualization::{
    VirtualAnchor, VirtualHeightIndex, VirtualItemKey, VirtualRange, VirtualViewport,
};

fn naive_offsets(heights: &[f32]) -> Vec<f64> {
    let mut offsets = Vec::with_capacity(heights.len() + 1);
    let mut acc = 0.0_f64;
    offsets.push(acc);
    for &h in heights {
        acc += f64::from(h);
        offsets.push(acc);
    }
    offsets
}

fn naive_index_at_offset(heights: &[f32], offset: f32) -> usize {
    if heights.is_empty() || offset.is_nan() || offset <= 0.0 {
        return 0;
    }
    let offsets = naive_offsets(heights);
    let total = *offsets.last().unwrap_or(&0.0);
    let target = f64::from(offset);
    if target >= total || offset >= (total as f32) {
        return heights.len() - 1;
    }
    (0..heights.len())
        .find(|&i| offsets[i + 1] > target)
        .unwrap_or(heights.len() - 1)
}

#[test]
fn height_index_matches_naive_prefix_sums_and_binary_lifting() {
    let n = 512;
    let default_h = 28.0;
    let mut index = VirtualHeightIndex::new(n, default_h);
    let mut expected = vec![default_h; n];

    assert_eq!(index.len(), n);
    assert!(!index.is_empty());
    assert_eq!(index.default_height(), default_h);
    assert_eq!(index.total_height(), n as f32 * default_h);

    // Mutate varied indices including zero-height collapsed rows and large variable rows.
    let updates = [
        (0, 44.0),
        (1, 0.0),
        (2, 0.0),
        (3, 19.5),
        (63, 140.25),
        (64, 12.0),
        (127, 0.0),
        (255, 88.75),
        (511, 61.5),
    ];
    for &(i, h) in &updates {
        let delta = index.set_measured_height(i, h);
        assert!((delta - (h - expected[i])).abs() < 1e-5);
        expected[i] = h;
        assert_eq!(index.height_of(i), Some(h));
    }

    // Invalid and out-of-bounds updates are ignored without mutation.
    assert_eq!(index.set_measured_height(n, 50.0), 0.0);
    assert_eq!(index.set_measured_height(10, -5.0), 0.0);
    assert_eq!(index.set_measured_height(10, f32::NAN), 0.0);
    assert_eq!(index.set_measured_height(10, f32::INFINITY), 0.0);
    assert_eq!(index.height_of(10), Some(default_h));
    assert_eq!(index.height_of(n), None);

    let offsets = naive_offsets(&expected);
    for (i, &exp_off) in offsets.iter().enumerate() {
        assert!(
            (index.offset_of(i) - exp_off as f32).abs() < 1e-4,
            "offset mismatch at index {i}"
        );
    }
    assert!((index.total_height() - *offsets.last().unwrap() as f32).abs() < 1e-4);

    // Probe edge offsets, exact boundaries (including zero-height runs), and interiors.
    let mut probes = vec![
        -25.0,
        f32::NAN,
        0.0,
        0.5,
        43.99,
        44.0,
        44.01,
        index.total_height(),
        index.total_height() + 500.0,
        f32::INFINITY,
    ];
    for i in [0, 1, 2, 3, 4, 62, 63, 64, 65, 126, 127, 128, 255, 510, 511] {
        let off = offsets[i] as f32;
        probes.push(off);
        probes.push(off + 0.25);
        if expected[i] > 1.0 {
            probes.push(off + expected[i] * 0.5);
        }
    }
    for probe in probes {
        assert_eq!(
            index.index_at_offset(probe),
            naive_index_at_offset(&expected, probe),
            "index_at_offset mismatch at probe {probe:?}"
        );
    }

    // Resize up and down, plus default height sanitization.
    index.resize(600, 0.0);
    assert_eq!(index.len(), 600);
    assert_eq!(index.default_height(), 1.0);
    assert_eq!(index.height_of(0), Some(44.0));
    assert_eq!(index.height_of(512), Some(1.0));
    assert_eq!(index.height_of(599), Some(1.0));

    index.resize(4, f32::NAN);
    assert_eq!(index.len(), 4);
    assert_eq!(index.default_height(), 1.0);
    assert!((index.total_height() - 63.5).abs() < 1e-4);
}

#[test]
fn viewport_100k_items_window_overscan_and_spacer_invariant() {
    let count = 100_000usize;
    let row_h = 36.0_f32;
    let keys: Vec<VirtualItemKey> = (1..=count as u64).map(VirtualItemKey).collect();
    let mut viewport = VirtualViewport::new(keys, row_h).with_overscan(4);

    assert_eq!(viewport.len(), count);
    assert!(!viewport.is_empty());
    assert_eq!(viewport.overscan(), 4);
    assert_eq!(viewport.total_height(), count as f32 * row_h);

    // Inject variable heights near the middle window before querying.
    let _ = viewport.update_measured_height(50_001, 72.0, 0.0);
    let _ = viewport.update_measured_height(50_002, 18.0, 0.0);

    for &scroll_y in &[0.0, 1_800_015.0, 3_599_900.0, 4_500_000.0] {
        let range = viewport.visible_range(scroll_y, 240.0);
        assert!(range.start < range.end);
        assert!(range.end <= count);
        assert_eq!(range.overscan_start, range.start.saturating_sub(4));
        assert_eq!(range.overscan_end, (range.end + 4).min(count));

        let rendered_height: f32 = (range.overscan_start..range.overscan_end)
            .filter_map(|i| viewport.height_index().height_of(i))
            .sum();
        let sum = range.leading_spacer + rendered_height + range.trailing_spacer;
        assert!(
            (sum - range.total_height).abs() < 1.0,
            "spacer sum {sum} != total_height {} at scroll {scroll_y}",
            range.total_height
        );
    }

    // Exact boundary check on uniform rows: [400_000, 400_200) -> 5 rows (10_000..10_005).
    let uniform_keys: Vec<VirtualItemKey> = (1..=count as u64).map(VirtualItemKey).collect();
    let uniform = VirtualViewport::new(uniform_keys, 40.0).with_overscan(3);
    let mid = uniform.visible_range(400_000.0, 200.0);
    assert_eq!(mid.start, 10_000);
    assert_eq!(mid.end, 10_005);
    assert_eq!(mid.overscan_start, 9_997);
    assert_eq!(mid.overscan_end, 10_008);
    assert_eq!(mid.leading_spacer, 9_997.0 * 40.0);
    assert_eq!(mid.trailing_spacer, (100_000 - 10_008) as f32 * 40.0);
    assert_eq!(mid.total_height, 4_000_000.0);
}

#[test]
fn capture_anchor_and_reconcile_pin_item_across_prepend_delete_and_reorder() {
    let initial_keys: Vec<VirtualItemKey> = (1..=10).map(VirtualItemKey).collect();
    let mut viewport = VirtualViewport::new(initial_keys, 40.0);

    // Give surviving keys distinct measured heights.
    let mut scroll = 0.0;
    let _ = viewport.update_measured_height(1, 55.0, scroll);
    let _ = viewport.update_measured_height(3, 70.0, scroll);
    let _ = viewport.update_measured_height(5, 25.0, scroll);

    // Scroll into item key 4 (index 3, offset 40 + 55 + 40 = 135, height 70).
    scroll = 155.0;
    let anchor = viewport.capture_anchor(scroll).expect("anchor exists");
    assert_eq!(anchor.key, VirtualItemKey(4));
    assert!((anchor.offset_in_viewport - (-20.0)).abs() < 1e-4);

    // 1. Prepend new keys before key 4.
    let mut prepended = vec![
        VirtualItemKey(100),
        VirtualItemKey(101),
        VirtualItemKey(102),
    ];
    prepended.extend_from_slice(viewport.keys());
    scroll = viewport.reconcile_keys(prepended, scroll, Some(anchor));
    let idx_after_prepend = viewport
        .keys()
        .iter()
        .position(|&k| k == VirtualItemKey(4))
        .unwrap();
    assert_eq!(idx_after_prepend, 6);
    assert_eq!(
        viewport.height_index().height_of(idx_after_prepend),
        Some(70.0)
    );
    assert!(
        ((viewport.height_index().offset_of(idx_after_prepend) - scroll)
            - anchor.offset_in_viewport)
            .abs()
            < 1e-4
    );

    // 2. Delete items above the anchor.
    let anchor2 = viewport.capture_anchor(scroll).unwrap();
    let after_delete: Vec<VirtualItemKey> = viewport
        .keys()
        .iter()
        .copied()
        .filter(|k| *k != VirtualItemKey(100) && *k != VirtualItemKey(2))
        .collect();
    scroll = viewport.reconcile_keys(after_delete, scroll, Some(anchor2));
    let idx_after_delete = viewport
        .keys()
        .iter()
        .position(|&k| k == VirtualItemKey(4))
        .unwrap();
    assert_eq!(
        viewport.height_index().height_of(idx_after_delete),
        Some(70.0)
    );
    assert!(
        ((viewport.height_index().offset_of(idx_after_delete) - scroll)
            - anchor2.offset_in_viewport)
            .abs()
            < 1e-4
    );

    // 3. Reorder keys while preserving anchor key 4 and measured heights.
    let anchor3 = viewport.capture_anchor(scroll).unwrap();
    let mut reordered = viewport.keys().to_vec();
    reordered.reverse();
    scroll = viewport.reconcile_keys(reordered, scroll, Some(anchor3));
    let idx_after_reorder = viewport
        .keys()
        .iter()
        .position(|&k| k == VirtualItemKey(4))
        .unwrap();
    assert_eq!(
        viewport.height_index().height_of(idx_after_reorder),
        Some(70.0)
    );
    assert!(
        ((viewport.height_index().offset_of(idx_after_reorder) - scroll)
            - anchor3.offset_in_viewport)
            .abs()
            < 1e-4
    );

    // 4. Missing anchor key falls back cleanly to clamped scroll_offset.
    let missing = VirtualAnchor {
        key: VirtualItemKey(999_999),
        offset_in_viewport: -10.0,
    };
    let unchanged = viewport.reconcile_keys(viewport.keys().to_vec(), scroll, Some(missing));
    assert_eq!(unchanged, scroll);
}

#[test]
fn update_measured_height_compensates_only_items_above_scroll_offset() {
    let keys: Vec<VirtualItemKey> = (0..10).map(VirtualItemKey).collect();
    let mut viewport = VirtualViewport::new(keys, 40.0);

    // Item 4 starts at 160.0 (< 180.0), item 5 starts at 200.0 (> 180.0).
    let mut scroll = 180.0;

    // Grow item 2 (offset 80.0 < 180.0) by +50.0 -> scroll compensates +50.0 to 230.0.
    scroll = viewport.update_measured_height(2, 90.0, scroll);
    assert_eq!(scroll, 230.0);
    assert_eq!(viewport.height_index().offset_of(5) - scroll, 20.0);

    // Shrink item 1 (offset 40.0 < 230.0) by -15.0 -> scroll compensates -15.0 to 215.0.
    scroll = viewport.update_measured_height(1, 25.0, scroll);
    assert_eq!(scroll, 215.0);
    assert_eq!(viewport.height_index().offset_of(5) - scroll, 20.0);

    // Grow item 6 (offset > scroll) -> scroll does not shift.
    let before_below = scroll;
    scroll = viewport.update_measured_height(6, 120.0, scroll);
    assert_eq!(scroll, before_below);

    // Item starting exactly at scroll_offset does not shift scroll.
    let item5_top = viewport.height_index().offset_of(5);
    let at_top_scroll = viewport.update_measured_height(5, 80.0, item5_top);
    assert_eq!(at_top_scroll, item5_top);

    // Invalid measurements or out-of-bounds indices leave scroll untouched.
    assert_eq!(viewport.update_measured_height(99, 100.0, scroll), scroll);
    assert_eq!(viewport.update_measured_height(0, -10.0, scroll), scroll);
    assert_eq!(viewport.update_measured_height(0, f32::NAN, scroll), scroll);
}

#[test]
fn empty_and_invalid_viewport_inputs_return_safe_ranges() {
    let empty = VirtualViewport::new(Vec::new(), -10.0).with_overscan(5);
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.total_height(), 0.0);
    assert_eq!(empty.height_index().default_height(), 1.0);
    assert_eq!(empty.capture_anchor(12.0), None);
    assert_eq!(empty.visible_range(12.0, 200.0), VirtualRange::default());

    let non_empty = VirtualViewport::new(vec![VirtualItemKey(1), VirtualItemKey(2)], 30.0);
    for invalid_vh in [0.0, -40.0, f32::NAN, f32::INFINITY] {
        let range = non_empty.visible_range(10.0, invalid_vh);
        assert_eq!(range.start, 0);
        assert_eq!(range.end, 0);
        assert_eq!(range.overscan_start, 0);
        assert_eq!(range.overscan_end, 0);
        assert_eq!(range.leading_spacer, 0.0);
        assert_eq!(range.trailing_spacer, 60.0);
        assert_eq!(range.total_height, 60.0);
    }

    // Negative / NaN scroll offsets clamp cleanly to 0.0.
    let top_range = non_empty.visible_range(f32::NAN, 45.0);
    assert_eq!(top_range.start, 0);
    assert_eq!(top_range.end, 2);
    let top_anchor = non_empty.capture_anchor(-20.0).unwrap();
    assert_eq!(
        top_anchor,
        VirtualAnchor {
            key: VirtualItemKey(1),
            offset_in_viewport: 0.0,
        }
    );
}
