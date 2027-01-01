use std::time::Duration;
use tekes_ui_motion::typing::{TypingConfig, TypingEngine, TypingMode};
fn at(t: f64) -> Duration {
    Duration::from_secs_f64(t)
}
#[test]
fn elapsed_time_releases_multiple_units_without_frame_rate_dependency() {
    let config = TypingConfig {
        units_per_second: 10.0,
        ..TypingConfig::default()
    };
    let mut coarse = TypingEngine::new(config).unwrap();
    coarse.append(20, at(0.0)).unwrap();
    let mut fine = coarse.clone();
    coarse.advance(at(0.35)).unwrap();
    for i in 1..=35 {
        fine.advance(at(f64::from(i) * 0.01)).unwrap();
    }
    assert_eq!(coarse.visible(), 4);
    assert_eq!(coarse.visible(), fine.visible());
    for i in 0..4 {
        assert!((coarse.opacity(i) - fine.opacity(i)).abs() < 1e-10);
    }
}
#[test]
fn append_one_or_a_batch_in_arrival_mode_and_do_not_bank_idle_credit() {
    let mut p = TypingEngine::new(TypingConfig {
        mode: TypingMode::Arrivals,
        ..TypingConfig::default()
    })
    .unwrap();
    p.append(1, at(5.0)).unwrap();
    assert_eq!(p.visible(), 1);
    p.append(8, at(5.1)).unwrap();
    assert_eq!(p.visible(), 9);
    let mut p = TypingEngine::new(TypingConfig {
        units_per_second: 10.0,
        ..TypingConfig::default()
    })
    .unwrap();
    p.append(1, at(0.0)).unwrap();
    p.advance(at(100.0)).unwrap();
    p.append(8, at(100.0)).unwrap();
    assert_eq!(p.visible(), 2);
    p.advance(at(100.21)).unwrap();
    assert_eq!(p.visible(), 4);
}
#[test]
fn chunk_boundaries_do_not_duplicate_release_slots() {
    let config = TypingConfig {
        units_per_second: 10.0,
        ..TypingConfig::default()
    };
    let mut a = TypingEngine::new(config).unwrap();
    a.append(6, at(0.0)).unwrap();
    let mut b = TypingEngine::new(config).unwrap();
    for _ in 0..3 {
        b.append(2, at(0.0)).unwrap();
    }
    a.advance(at(0.21)).unwrap();
    b.advance(at(0.21)).unwrap();
    assert_eq!(a.visible(), b.visible());
    assert_eq!(a.visible(), 3);
}
#[test]
fn pause_freezes_reveal_and_fade_then_resumes_and_settles() {
    let mut p = TypingEngine::new(TypingConfig::default()).unwrap();
    p.append(20, at(0.0)).unwrap();
    p.pause(at(0.1)).unwrap();
    let count = p.visible();
    let opacity = p.opacity(count - 1);
    p.advance(at(20.0)).unwrap();
    assert_eq!(p.visible(), count);
    assert_eq!(p.opacity(count - 1), opacity);
    assert!(!p.needs_frame());
    p.resume(at(20.0)).unwrap();
    p.advance(at(25.0)).unwrap();
    assert_eq!(p.visible(), 20);
    assert_eq!(p.opacity(19), 1.0);
    assert!(!p.needs_frame());
}
#[test]
fn bounded_latency_catches_bursts_and_reduced_motion_stops_frames() {
    let mut p = TypingEngine::new(TypingConfig {
        max_latency: Some(at(0.25)),
        ..TypingConfig::default()
    })
    .unwrap();
    p.append(1000, at(0.0)).unwrap();
    p.advance(at(0.26)).unwrap();
    assert_eq!(p.visible(), 1000);
    p.set_reduced_motion(true).unwrap();
    assert_eq!(p.opacity(999), 1.0);
    assert!(!p.needs_frame());
    p.append(10, at(0.3)).unwrap();
    assert_eq!(p.visible(), 1010);
    assert!(!p.needs_frame());
}
#[test]
fn invalid_input_is_rejected_without_dropping_buffered_units() {
    let mut p = TypingEngine::new(TypingConfig::default()).unwrap();
    p.append(4, at(1.0)).unwrap();
    assert!(p.append(70000, at(2.0)).is_err());
    assert_eq!(p.available(), 4);
    assert!(p.advance(at(0.0)).is_err());
    assert!(
        p.set_config(TypingConfig {
            units_per_second: f64::NAN,
            ..TypingConfig::default()
        })
        .is_err()
    );
}

#[test]
fn arrival_timeline_uses_centralized_defaults_coalesces_and_prunes() {
    use tekes_ui_motion::typing::{ArrivalRevealConfig, ArrivalTimeline, MAX_ACTIVE_ARRIVAL_SPANS};
    let config = ArrivalRevealConfig::default();
    assert_eq!(config.duration, Duration::from_millis(230));
    assert!((config.initial_opacity - 0.16).abs() < 1e-6);
    assert_eq!(config.stagger_per_unit, Duration::from_millis(10));
    assert_eq!(config.stagger_cap, Duration::from_millis(85));
    assert_eq!(config.reduced_duration, Duration::from_millis(80));
    assert!((config.reduced_initial_opacity - 0.60).abs() < 1e-6);
    assert_eq!(config.reduced_stagger_cap, Duration::ZERO);
    assert!(config.validate().is_ok());

    let mut timeline = ArrivalTimeline::default();
    assert_eq!(timeline.mode(), TypingMode::Arrivals);
    assert!(
        timeline
            .record_arrival_units(0..5, 5, at(0.0), false)
            .unwrap()
    );
    assert_eq!(timeline.spans()[0].stagger, Duration::from_millis(40));
    // Same-timestamp contiguous arrival coalesces into one span with capped stagger.
    assert!(
        timeline
            .record_arrival_units(5..10, 5, at(0.0), false)
            .unwrap()
    );
    assert_eq!(timeline.spans().len(), 1);
    assert_eq!(timeline.spans()[0].range, 0..10);
    assert_eq!(timeline.spans()[0].stagger, Duration::from_millis(85));
    // Head and tail are both immediately visible at initial opacity on t = 0.
    assert!((timeline.opacity_at(0, at(0.0)) - 0.16).abs() < 1e-5);
    assert!((timeline.opacity_at(9, at(0.0)) - 0.16).abs() < 1e-5);
    assert_eq!(timeline.opacity_at(10, at(0.0)), 1.0);

    // At +85ms, head leads mid which leads tail smoothly within the single batch.
    let h85 = timeline.opacity_at(0, at(0.085));
    let m85 = timeline.opacity_at(4, at(0.085));
    let t85 = timeline.opacity_at(9, at(0.085));
    assert!(h85 > m85 && m85 > t85);
    assert!((t85 - 0.16).abs() < 1e-5);

    // Overlapping batch at +80ms gets its own independent timer without dimming batch 1.
    let prev_b1_head = timeline.opacity_at(0, at(0.08));
    assert!(
        timeline
            .record_arrival_units(10..16, 6, at(0.08), false)
            .unwrap()
    );
    assert_eq!(timeline.spans().len(), 2);
    assert!(timeline.opacity_at(0, at(0.08)) >= prev_b1_head);
    assert!((timeline.opacity_at(10, at(0.08)) - 0.16).abs() < 1e-5);

    // First batch settles at 230ms + 85ms = 315ms while second continues.
    assert!(timeline.advance(at(0.315), false).unwrap());
    assert_eq!(timeline.spans().len(), 1);
    assert_eq!(timeline.opacity_at(0, at(0.315)), 1.0);
    assert_eq!(timeline.opacity_at(9, at(0.315)), 1.0);
    assert!(timeline.opacity_at(15, at(0.315)) < 1.0);

    // Second batch (6 units -> 50ms stagger) settles cleanly at 80 + 230 + 50 = 360ms.
    assert!(!timeline.advance(at(0.36), false).unwrap());
    assert!(!timeline.is_active());
    assert_eq!(timeline.spans().len(), 0);

    // Backward clock is rejected atomically.
    assert!(timeline.advance(at(0.10), false).is_err());

    // Rapid burst beyond MAX_ACTIVE_ARRIVAL_SPANS remains bounded.
    let mut burst = ArrivalTimeline::default();
    for i in 0..(MAX_ACTIVE_ARRIVAL_SPANS * 2) {
        let _ = burst.record_arrival_units(i..i + 1, 1, Duration::from_millis(i as u64), false);
    }
    assert!(burst.spans().len() <= MAX_ACTIVE_ARRIVAL_SPANS);
}

#[test]
fn arrival_timeline_stagger_caps_5_10_20_and_never_dims_on_truncation_or_merge() {
    use tekes_ui_motion::typing::{ArrivalRevealConfig, ArrivalTimeline};
    let config = ArrivalRevealConfig::default();
    assert_eq!(config.stagger_for_units(1, false), Duration::ZERO);
    assert_eq!(
        config.stagger_for_units(5, false),
        Duration::from_millis(40)
    );
    assert_eq!(
        config.stagger_for_units(10, false),
        Duration::from_millis(85)
    );
    assert_eq!(
        config.stagger_for_units(20, false),
        Duration::from_millis(85)
    );
    assert_eq!(
        config.stagger_for_units(200, false),
        Duration::from_millis(85)
    );
    assert_eq!(config.stagger_for_units(20, true), Duration::ZERO);

    // Truncating an active staggered span scales stagger proportionally so surviving units never dim.
    let mut tr = ArrivalTimeline::default();
    assert!(tr.record_arrival_units(0..10, 10, at(0.0), false).unwrap());
    let before = tr.opacity_at(2, at(0.12));
    tr.truncate_to(3);
    assert_eq!(tr.spans().len(), 1);
    assert_eq!(tr.spans()[0].range, 0..3);
    let after = tr.opacity_at(2, at(0.12));
    assert!(
        (after - before).abs() < 1e-5,
        "truncated unit dimmed backward: before={before} after={after}"
    );
}

#[test]
fn arrival_timeline_reduced_motion_and_truncation_preserve_monotonicity() {
    use tekes_ui_motion::typing::ArrivalTimeline;
    let mut timeline = ArrivalTimeline::default();
    assert!(
        timeline
            .record_arrival_units(0..8, 8, at(1.0), true)
            .unwrap()
    );
    assert_eq!(timeline.spans()[0].stagger, Duration::ZERO);
    assert!((timeline.opacity_at(0, at(1.0)) - 0.60).abs() < 1e-5);
    assert!((timeline.opacity_at(7, at(1.0)) - 0.60).abs() < 1e-5);
    assert!(timeline.advance(at(1.04), true).unwrap());
    assert!(timeline.opacity_at(0, at(1.04)) > 0.75);
    assert!(!timeline.advance(at(1.08), true).unwrap());
    assert!(!timeline.is_active());

    // Mid-flight switch to Reduced Motion must never dim backward and settles within 80ms.
    let mut mid = ArrivalTimeline::default();
    assert!(mid.record_arrival_units(0..10, 10, at(0.0), false).unwrap());
    let before_head = mid.opacity_at(0, at(0.02));
    let before_tail = mid.opacity_at(9, at(0.02));
    assert!(mid.advance(at(0.02), true).unwrap());
    let after_head = mid.opacity_at(0, at(0.02));
    let after_tail = mid.opacity_at(9, at(0.02));
    assert!(after_head >= before_head && after_head >= 0.60);
    assert!(after_tail >= before_tail && after_tail >= 0.60);
    assert!(!mid.advance(at(0.08), true).unwrap());

    // Truncation clamps and drops out-of-range spans.
    let mut tr = ArrivalTimeline::default();
    assert!(tr.record_arrival_units(0..5, 5, at(0.0), false).unwrap());
    assert!(tr.record_arrival_units(5..10, 5, at(0.05), false).unwrap());
    tr.truncate_to(3);
    assert_eq!(tr.spans().len(), 1);
    assert_eq!(tr.spans()[0].range, 0..3);
}
