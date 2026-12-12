use std::time::Duration;
use tekes_ui_controls::ux_primitives::{
    ChoiceDescriptor, ChoiceSymmetryIssue, LocalEditQueue, LwwMap, LwwRegister, OptimisticState,
    OptimisticToken, PendingEdit, PrefetchIntent, ResourcePhase, RevalidatingResource,
    UrlQueryState, audit_choice_symmetry,
};
use tekes_ui_scene::Point;

#[test]
fn optimistic_state_commit_rollback_and_race_fencing() {
    let mut state = OptimisticState::new("initial".to_owned());
    assert_eq!(state.value(), "initial");
    assert_eq!(state.committed(), "initial");
    assert!(!state.has_pending());
    assert_eq!(state.pending_count(), 0);

    let t1 = state.apply_optimistic("draft-1".to_owned());
    let t2 = state.apply_optimistic("draft-2".to_owned());
    let t3 = state.apply_optimistic("draft-3".to_owned());

    assert!(state.has_pending());
    assert_eq!(state.pending_count(), 3);
    assert_eq!(state.value(), "draft-3");
    assert_eq!(state.committed(), "initial");

    // Rolling back an intermediate token removes only that entry.
    assert!(state.rollback(t2));
    assert!(!state.rollback(t2));
    assert_eq!(state.pending_count(), 2);
    assert_eq!(state.value(), "draft-3");

    // Committing t3 retires t1 as well and updates committed value.
    assert!(state.commit(t3));
    assert_eq!(state.committed(), "draft-3");
    assert_eq!(state.value(), "draft-3");
    assert!(!state.has_pending());
    assert_eq!(state.pending_count(), 0);

    // Late/stale or unknown tokens are fenced.
    assert!(!state.commit(t1));
    assert!(!state.commit(t3));
    assert!(!state.commit(OptimisticToken(0)));
    assert!(!state.commit(OptimisticToken(999)));
    assert!(!state.rollback(t1));
}

#[test]
fn optimistic_state_idempotency_and_partial_commit() {
    let mut state = OptimisticState::new(0_i32);

    let t1 = state
        .apply_idempotent("op-1", 10)
        .expect("first idempotent key should apply");
    assert_eq!(state.apply_idempotent("op-1", 99), None);
    let t2 = state
        .apply_idempotent("op-2", 20)
        .expect("second idempotent key should apply");

    // Committing t1 preserves newer pending t2.
    assert!(state.commit(t1));
    assert_eq!(*state.committed(), 10);
    assert_eq!(*state.value(), 20);
    assert_eq!(state.pending_count(), 1);
    // Committed idempotency key remains blocked from replay.
    assert_eq!(state.apply_idempotent("op-1", 100), None);

    // Rolling back t2 releases "op-2" so it can be retried cleanly.
    assert!(state.rollback(t2));
    assert_eq!(*state.value(), 10);
    assert!(!state.has_pending());
    let t3 = state
        .apply_idempotent("op-2", 30)
        .expect("rolled-back key should be retryable");
    assert!(t3 > t2);
    assert!(state.commit(t3));
    assert_eq!(*state.committed(), 30);
}

#[test]
fn revalidating_resource_swr_fencing_and_spinner_delay() {
    let mut res: RevalidatingResource<String> = RevalidatingResource::new();
    assert_eq!(res.phase(), ResourcePhase::Idle);
    assert_eq!(res.data(), None);
    assert_eq!(res.error(), None);
    assert!(!res.should_show_spinner(Duration::from_secs(1), Duration::from_millis(150)));
    assert!(!res.resolve(0, "invalid".to_owned()));
    assert!(!res.fail(0, "invalid"));

    let g1 = res.begin_fetch(Duration::from_millis(100));
    assert_eq!(res.phase(), ResourcePhase::Loading);
    assert!(!res.should_show_spinner(Duration::from_millis(249), Duration::from_millis(150)));
    assert!(res.should_show_spinner(Duration::from_millis(250), Duration::from_millis(150)));

    // Supersede g1 with g2.
    let g2 = res.begin_fetch(Duration::from_millis(200));
    assert!(!res.resolve(g1, "stale".to_owned()));
    assert!(!res.fail(g1, "stale error"));
    assert_eq!(res.phase(), ResourcePhase::Loading);

    assert!(res.resolve(g2, "fresh-1".to_owned()));
    assert_eq!(res.phase(), ResourcePhase::Ready);
    assert_eq!(res.data().map(String::as_str), Some("fresh-1"));
    assert_eq!(res.error(), None);
    assert!(!res.should_show_spinner(Duration::from_secs(5), Duration::from_millis(150)));

    // Revalidating keeps stale data and suppresses initial spinner.
    let g3 = res.begin_fetch(Duration::from_secs(1));
    assert_eq!(res.phase(), ResourcePhase::Revalidating);
    assert_eq!(res.data().map(String::as_str), Some("fresh-1"));
    assert!(!res.should_show_spinner(Duration::from_secs(10), Duration::from_millis(150)));

    // Failure preserves stale data and records error.
    assert!(res.fail(g3, "network timeout"));
    assert_eq!(res.phase(), ResourcePhase::Failed);
    assert_eq!(res.data().map(String::as_str), Some("fresh-1"));
    assert_eq!(res.error(), Some("network timeout"));
}

#[test]
fn revalidating_resource_with_initial_starts_ready() {
    let mut res = RevalidatingResource::with_initial(42_u32);
    assert_eq!(res.phase(), ResourcePhase::Ready);
    assert_eq!(res.data(), Some(&42));
    let g1 = res.begin_fetch(Duration::from_millis(10));
    assert_eq!(res.phase(), ResourcePhase::Revalidating);
    assert!(res.resolve(g1, 84));
    assert_eq!(res.data(), Some(&84));
}

#[test]
fn url_query_state_parse_encode_and_format() {
    let empty = UrlQueryState::new();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.encode(), "");
    assert_eq!(empty.format_with_base("/items"), "/items");

    let parsed = UrlQueryState::parse(
        "https://example.com/search?z=last&q=hello+world&utf8=%E4%B8%AD%E6%96%87&flag#section-2",
    );
    assert_eq!(parsed.len(), 4);
    assert_eq!(parsed.get("q"), Some("hello world"));
    assert_eq!(parsed.get("utf8"), Some("中文"));
    assert_eq!(parsed.get("z"), Some("last"));
    assert_eq!(parsed.get("flag"), Some(""));

    // URL without query string yields empty params.
    assert!(UrlQueryState::parse("https://example.com/docs#top?ignored=1").is_empty());
    assert!(UrlQueryState::parse("/local/path").is_empty());

    // Raw query string and malformed percent handling.
    let raw = UrlQueryState::parse("?b=1%2B2&a=ok%ZZ");
    assert_eq!(raw.get("b"), Some("1+2"));
    assert_eq!(raw.get("a"), Some("ok%ZZ"));

    // Canonical sorted RFC-3986 encoding.
    let mut state = UrlQueryState::new();
    state.set("unreserved", "AZaz09-_.~");
    state.set("a key", "100% safe");
    assert_eq!(
        state.encode(),
        "a%20key=100%25%20safe&unreserved=AZaz09-_.~"
    );
    assert_eq!(
        state.format_with_base("/search#results"),
        "/search?a%20key=100%25%20safe&unreserved=AZaz09-_.~#results"
    );
    assert_eq!(
        state.format_with_base("https://example.com/search?mode=fast"),
        "https://example.com/search?mode=fast&a%20key=100%25%20safe&unreserved=AZaz09-_.~"
    );

    assert_eq!(state.remove("a key").as_deref(), Some("100% safe"));
    assert_eq!(state.len(), 1);
}

#[test]
fn prefetch_intent_dwell_velocity_and_reset() {
    let mut intent = PrefetchIntent::new(Duration::from_millis(120), 200.0);

    // Enter target 1.
    assert_eq!(
        intent.pointer_move(1, Point::new(10.0, 10.0), Duration::from_millis(0)),
        None
    );
    // Slow move before dwell elapses: 5pt in 50ms = 100 pt/s <= 200 pt/s.
    assert_eq!(
        intent.pointer_move(1, Point::new(15.0, 10.0), Duration::from_millis(50)),
        None
    );
    // Dwell completes at 120ms: 2pt in 70ms < 200 pt/s -> triggers once.
    assert_eq!(
        intent.pointer_move(1, Point::new(17.0, 10.0), Duration::from_millis(120)),
        Some(1)
    );
    // Subsequent dwell on same target does not re-trigger.
    assert_eq!(
        intent.pointer_move(1, Point::new(17.0, 10.0), Duration::from_millis(300)),
        None
    );

    // Switching target resets dwell timer.
    assert_eq!(
        intent.pointer_move(2, Point::new(100.0, 10.0), Duration::from_millis(310)),
        None
    );
    // Fast fly-over (100pt in 50ms = 2000 pt/s > 200 pt/s) resets dwell timer.
    assert_eq!(
        intent.pointer_move(2, Point::new(200.0, 10.0), Duration::from_millis(360)),
        None
    );
    // 100ms after fast move (460ms - 360ms = 100ms < 120ms): still not triggered.
    assert_eq!(
        intent.pointer_move(2, Point::new(200.0, 10.0), Duration::from_millis(460)),
        None
    );
    // 120ms after fast move (480ms - 360ms = 120ms): now triggers.
    assert_eq!(
        intent.pointer_move(2, Point::new(200.0, 10.0), Duration::from_millis(480)),
        Some(2)
    );

    // Non-finite point resets tracking.
    intent.reset_target();
    assert_eq!(
        intent.pointer_move(3, Point::new(f32::NAN, 0.0), Duration::from_millis(500)),
        None
    );
    assert_eq!(
        intent.pointer_move(3, Point::new(0.0, 0.0), Duration::from_millis(510)),
        None
    );
    intent.cancel();
    assert_eq!(
        intent.pointer_move(3, Point::new(0.0, 0.0), Duration::from_millis(700)),
        None
    );
}

#[test]
fn local_edit_queue_offline_capacity_idempotency_and_retry() {
    // Capacity clamps to at least 1.
    let mut min_q = LocalEditQueue::new(0);
    assert!(min_q.enqueue("k1", "op1").is_some());
    assert_eq!(min_q.enqueue("k2", "op2"), None);

    let mut queue = LocalEditQueue::new(2);
    assert!(queue.is_empty());
    assert!(!queue.is_offline());

    // Empty key is rejected.
    assert_eq!(queue.enqueue("", "bad"), None);

    queue.set_offline(true);
    assert!(queue.is_offline());
    let id1 = queue.enqueue("edit-1", "rename").expect("enqueues offline");
    assert_eq!(queue.enqueue("edit-1", "dup"), None);
    let id2 = queue.enqueue("edit-2", "move").expect("enqueues second");
    // Capacity full; "edit-3" must not be poisoned when rejected.
    assert_eq!(queue.enqueue("edit-3", "color"), None);
    assert_eq!(queue.len(), 2);

    // Offline blocks syncing.
    assert!(queue.next_to_sync().is_none());

    queue.set_offline(false);
    let first: PendingEdit<&str> = queue.next_to_sync().expect("edit-1 ready").clone();
    assert_eq!(first.id, id1);
    assert_eq!(first.idempotency_key, "edit-1");
    assert_eq!(first.attempts, 0);

    // Single in-flight constraint blocks next_to_sync until ack/fail_retry.
    assert!(queue.next_to_sync().is_none());
    assert!(!queue.ack(id2));
    assert!(!queue.fail_retry(id2));

    assert!(queue.fail_retry(id1));
    let retried = queue.next_to_sync().expect("edit-1 retried");
    assert_eq!(retried.id, id1);
    assert_eq!(retried.attempts, 1);

    assert!(queue.ack(id1));
    assert_eq!(queue.len(), 1);
    // Acked key cannot be re-enqueued, while previously capacity-rejected key can.
    assert_eq!(queue.enqueue("edit-1", "replay"), None);
    let id3 = queue
        .enqueue("edit-3", "color")
        .expect("capacity freed and key not poisoned");

    let second = queue.next_to_sync().expect("edit-2 ready");
    assert_eq!(second.id, id2);
    assert!(queue.ack(id2));

    let third = queue.next_to_sync().expect("edit-3 ready");
    assert_eq!(third.id, id3);
    assert!(queue.ack(id3));
    assert!(queue.is_empty());
}

#[test]
fn lww_register_convergence_and_tie_breaking() {
    let mut reg_a = LwwRegister::new("alpha", 1);
    let mut reg_b = LwwRegister::new("beta", 2);
    assert_eq!(reg_a.peer_id(), 1);
    assert_eq!(reg_a.clock(), 0);

    // Equal clock: higher peer_id (2 > 1) wins.
    assert!(reg_a.merge(&reg_b));
    assert_eq!(*reg_a.value(), "beta");
    // Idempotent second merge returns false.
    assert!(!reg_a.merge(&reg_b));
    assert!(!reg_b.merge(&reg_a));

    // Local write advances clock to 1 and beats peer 2's clock 0.
    reg_a.set("alpha-2");
    assert_eq!(reg_a.clock(), 1);
    assert!(reg_b.merge(&reg_a));
    assert_eq!(*reg_b.value(), "alpha-2");
    assert_eq!(reg_b.clock(), 1);
    // Peer B's own peer_id stays 2.
    assert_eq!(reg_b.peer_id(), 2);

    // Subsequent write on B advances clock to 2.
    reg_b.set("beta-2");
    assert_eq!(reg_b.clock(), 2);
    assert!(reg_a.merge(&reg_b));
    assert_eq!(*reg_a.value(), "beta-2");
}

#[test]
fn lww_map_tombstones_and_lamport_convergence() {
    let mut map_a = LwwMap::new(1);
    let mut map_b = LwwMap::new(2);

    map_a.insert("theme".to_owned(), "light".to_owned());
    map_b.insert("theme".to_owned(), "dark".to_owned());
    map_b.insert("density".to_owned(), "compact".to_owned());

    // Merge both directions: "theme" at clock 1 breaks tie toward peer 2 ("dark").
    assert!(map_a.merge(&map_b));
    assert!(!map_a.merge(&map_b));
    assert_eq!(
        map_a.get(&"theme".to_owned()).map(String::as_str),
        Some("dark")
    );
    assert_eq!(
        map_a.get(&"density".to_owned()).map(String::as_str),
        Some("compact")
    );
    assert_eq!(map_a.len(), 2);

    // Removing on A creates a tombstone at a higher Lamport clock (clock 3 > clock 1).
    map_a.remove(&"theme".to_owned());
    assert_eq!(map_a.get(&"theme".to_owned()), None);
    assert_eq!(map_a.len(), 1);

    assert!(map_b.merge(&map_a));
    assert_eq!(map_b.get(&"theme".to_owned()), None);
    assert_eq!(map_b.len(), 1);
    assert!(!map_b.is_empty());

    map_b.remove(&"density".to_owned());
    assert!(map_a.merge(&map_b));
    assert!(map_a.is_empty());
    assert_eq!(map_a.len(), 0);

    // Reinserting at a newer clock resurrects the key across peers.
    map_a.insert("theme".to_owned(), "solar".to_owned());
    assert!(map_b.merge(&map_a));
    assert_eq!(
        map_b.get(&"theme".to_owned()).map(String::as_str),
        Some("solar")
    );
    assert_eq!(map_b.len(), 1);
}

#[test]
fn choice_symmetry_auditor_flags_dark_patterns_and_accepts_balanced_choices() {
    assert!(audit_choice_symmetry(&[]).is_empty());

    let safe_confirm = vec![
        ChoiceDescriptor {
            label: "Save".to_owned(),
            is_primary: true,
            is_destructive: false,
            is_cancel: false,
            visible: true,
        },
        ChoiceDescriptor {
            label: "Cancel".to_owned(),
            is_primary: false,
            is_destructive: false,
            is_cancel: true,
            visible: true,
        },
    ];
    assert!(audit_choice_symmetry(&safe_confirm).is_empty());

    let safe_destructive = vec![
        ChoiceDescriptor {
            label: "Delete".to_owned(),
            is_primary: false,
            is_destructive: true,
            is_cancel: false,
            visible: true,
        },
        ChoiceDescriptor {
            label: "Keep".to_owned(),
            is_primary: true,
            is_destructive: false,
            is_cancel: true,
            visible: true,
        },
    ];
    assert!(audit_choice_symmetry(&safe_destructive).is_empty());

    // Hidden cancel in a non-destructive prompt.
    let hidden_cancel = vec![
        ChoiceDescriptor {
            label: "Accept".to_owned(),
            is_primary: true,
            is_destructive: false,
            is_cancel: false,
            visible: true,
        },
        ChoiceDescriptor {
            label: "Decline".to_owned(),
            is_primary: false,
            is_destructive: false,
            is_cancel: true,
            visible: false,
        },
    ];
    assert_eq!(
        audit_choice_symmetry(&hidden_cancel),
        vec![ChoiceSymmetryIssue::HiddenCancelOption]
    );

    // Primary destructive with no cancel at all.
    let no_cancel_destructive = vec![ChoiceDescriptor {
        label: "Delete Forever".to_owned(),
        is_primary: true,
        is_destructive: true,
        is_cancel: false,
        visible: true,
    }];
    assert_eq!(
        audit_choice_symmetry(&no_cancel_destructive),
        vec![
            ChoiceSymmetryIssue::MissingCancelPath,
            ChoiceSymmetryIssue::DestructivePrimaryWithoutSafeDefault,
        ]
    );

    // Primary destructive paired with hidden cancel + second primary button.
    let dark_pattern_combo = vec![
        ChoiceDescriptor {
            label: "Delete".to_owned(),
            is_primary: true,
            is_destructive: true,
            is_cancel: false,
            visible: true,
        },
        ChoiceDescriptor {
            label: "Upgrade Instead".to_owned(),
            is_primary: true,
            is_destructive: false,
            is_cancel: false,
            visible: true,
        },
        ChoiceDescriptor {
            label: "Cancel".to_owned(),
            is_primary: false,
            is_destructive: false,
            is_cancel: true,
            visible: false,
        },
    ];
    assert_eq!(
        audit_choice_symmetry(&dark_pattern_combo),
        vec![
            ChoiceSymmetryIssue::HiddenCancelOption,
            ChoiceSymmetryIssue::MissingCancelPath,
            ChoiceSymmetryIssue::DestructivePrimaryWithoutSafeDefault,
            ChoiceSymmetryIssue::AsymmetricProminence,
        ]
    );
}

#[test]
fn default_generic_type_parameters_compile_for_registry() {
    fn assert_debug<T: std::fmt::Debug>() {}
    assert_debug::<OptimisticState>();
    assert_debug::<RevalidatingResource>();
    assert_debug::<PendingEdit>();
    assert_debug::<LocalEditQueue>();
    assert_debug::<LwwRegister>();
    assert_debug::<LwwMap>();
}
