use std::time::Duration;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ControlMotionContext,
    composition::{
        AccessibilityAction, Component, ComponentId, CompositionError, Content, ContentAction,
        ContentActionKind, ContentActionSource, ContentEvent, ContentHost, ContentRole,
        ToastContent,
    },
    extended::{NoticeTone, Toast},
    feedback_view::ToastView,
};
use tekes_ui_motion::{CancelBehavior, FlipDelta, FlipRect, FlipTransition, presets};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};

const TOAST_ID: ComponentId = ComponentId(4920);
const UNDO_ID: ComponentId = ComponentId(4921);
const DISMISS_ID: ComponentId = ComponentId(4922);

struct TestText {
    now: Duration,
    reduced_motion: bool,
}

impl Default for TestText {
    fn default() -> Self {
        Self {
            now: Duration::ZERO,
            reduced_motion: true,
        }
    }
}

impl ButtonTextRenderer for TestText {
    fn motion_context(&self) -> Option<ControlMotionContext> {
        Some(ControlMotionContext {
            now: self.now,
            reduced_motion: self.reduced_motion,
        })
    }

    fn measure(&mut self, text: &str, _: proposal::TextRole, max_width: f32) -> Size {
        let natural = text.chars().count() as f32 * 8.0;
        let max_w = if max_width.is_finite() {
            max_width.max(0.0)
        } else {
            f32::MAX
        };
        if max_w > 0.0 && natural > max_w {
            let lines = (natural / max_w).ceil().max(1.0);
            Size::new(max_w, lines * 18.0)
        } else {
            Size::new(natural.min(max_w), 18.0)
        }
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

fn render_toast(host: &mut ContentHost, text: &mut TestText, width: f32, height: f32) {
    let frame = Rect::new(0.0, 0.0, width, height);
    host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
        .unwrap();
}

fn make_toast_with_undo() -> ContentHost {
    let toast = ToastContent::new(
        "Toast",
        Toast::new("Item deleted", NoticeTone::Info, 5000),
        DISMISS_ID,
    )
    .unwrap()
    .with_action("Undo", UNDO_ID)
    .unwrap();
    let mut host = ContentHost::with_actions(Content::new(TOAST_ID, toast)).unwrap();
    let mut text = TestText::default();
    render_toast(&mut host, &mut text, 420.0, 120.0);
    host
}

#[test]
fn default_toast_preserves_single_dismiss_behavior_and_measure_parity() {
    let mut text = TestText::default();
    let legacy = ToastView::measure(
        &mut text,
        "Saved changes",
        360.0,
        proposal::TextRole::UiBody,
    );
    let delegated = ToastView::measure_with_action(
        &mut text,
        "Saved changes",
        None,
        360.0,
        proposal::TextRole::UiBody,
    );
    let whitespace_action = ToastView::measure_with_action(
        &mut text,
        "Saved changes",
        Some("   "),
        360.0,
        proposal::TextRole::UiBody,
    );
    assert_eq!(legacy, delegated);
    assert_eq!(legacy, whitespace_action);

    let toast = ToastContent::new(
        "Toast",
        Toast::new("Saved changes", NoticeTone::Success, 3000),
        DISMISS_ID,
    )
    .unwrap();
    assert_eq!(toast.children().len(), 1);
    assert!(!toast.action_activated());

    let mut host = ContentHost::with_actions(Content::new(TOAST_ID, toast)).unwrap();
    render_toast(&mut host, &mut text, 360.0, 120.0);

    let targets: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(targets, vec![DISMISS_ID]);

    let dismiss_center = host.get(DISMISS_ID).unwrap().frame().center();
    assert!(
        host.event(&ContentEvent::PointerDown(dismiss_center))
            .consumed
    );
    assert!(
        host.event(&ContentEvent::PointerUp(dismiss_center))
            .activated
    );

    let toast_ref = host
        .get(TOAST_ID)
        .unwrap()
        .component::<ToastContent>()
        .unwrap();
    assert!(!toast_ref.model().visible);
    assert!(!toast_ref.action_activated());
    assert_eq!(
        host.drain_actions(),
        vec![ContentAction {
            target: DISMISS_ID,
            kind: ContentActionKind::Activate,
            source: ContentActionSource::Pointer,
        }]
    );
}

#[test]
fn with_action_validates_label_and_duplicate_id() {
    let base = || {
        ToastContent::new(
            "Toast",
            Toast::new("Deleted", NoticeTone::Warning, 4000),
            DISMISS_ID,
        )
        .unwrap()
    };

    assert_eq!(
        base().with_action("", UNDO_ID).unwrap_err(),
        CompositionError::EmptyAccessibleName
    );
    assert_eq!(
        base().with_action("  \t\n ", UNDO_ID).unwrap_err(),
        CompositionError::EmptyAccessibleName
    );
    assert_eq!(
        base().with_action("Undo", DISMISS_ID).unwrap_err(),
        CompositionError::DuplicateId(DISMISS_ID)
    );

    let valid = base().with_action("Undo", UNDO_ID).unwrap();
    assert_eq!(valid.children().len(), 2);
    assert_eq!(valid.children()[0].id(), UNDO_ID);
    assert_eq!(valid.children()[1].id(), DISMISS_ID);
    assert!(valid.validate().is_ok());
}

#[test]
fn secondary_action_layout_is_non_overlapping_in_wide_and_narrow_widths() {
    let mut text = TestText::default();

    // Wide (non-stacked): message on the left, Undo then Dismiss on the right.
    let wide_size = ToastView::measure_with_action(
        &mut text,
        "Archived message",
        Some("Undo"),
        420.0,
        proposal::TextRole::UiBody,
    );
    let mut wide_host = make_toast_with_undo();
    render_toast(&mut wide_host, &mut text, wide_size.width, wide_size.height);
    let wide_toast = wide_host
        .get(TOAST_ID)
        .unwrap()
        .component::<ToastContent>()
        .unwrap();
    let wide_frame = wide_toast.layout().frame;
    let wide_msg = wide_toast.layout().content;
    let wide_undo = wide_host.get(UNDO_ID).unwrap().frame();
    let wide_dismiss = wide_host.get(DISMISS_ID).unwrap().frame();
    assert!(!wide_undo.is_empty());
    assert!(!wide_dismiss.is_empty());
    assert!(wide_msg.max_x() < wide_undo.min_x());
    assert!(wide_undo.max_x() < wide_dismiss.min_x());
    assert!(wide_undo.intersection(&wide_dismiss).is_none());
    assert!(wide_undo.intersection(&wide_msg).is_none());
    assert!(wide_dismiss.intersection(&wide_msg).is_none());
    assert!(wide_dismiss.max_x() <= wide_frame.max_x());
    assert!(wide_undo.max_y() <= wide_frame.max_y());
    assert!(wide_dismiss.max_y() <= wide_frame.max_y());

    // Narrow (< 280 pt), side-by-side row below message.
    let narrow_size = ToastView::measure_with_action(
        &mut text,
        "Archived message",
        Some("Undo"),
        220.0,
        proposal::TextRole::UiBody,
    );
    let mut narrow_host = make_toast_with_undo();
    render_toast(
        &mut narrow_host,
        &mut text,
        narrow_size.width,
        narrow_size.height,
    );
    let narrow_toast = narrow_host
        .get(TOAST_ID)
        .unwrap()
        .component::<ToastContent>()
        .unwrap();
    let narrow_frame = narrow_toast.layout().frame;
    let narrow_msg = narrow_toast.layout().content;
    let narrow_undo = narrow_host.get(UNDO_ID).unwrap().frame();
    let narrow_dismiss = narrow_host.get(DISMISS_ID).unwrap().frame();
    assert!(!narrow_undo.is_empty());
    assert!(!narrow_dismiss.is_empty());
    assert!(narrow_undo.min_y() > narrow_msg.max_y());
    assert!(narrow_dismiss.min_y() > narrow_msg.max_y());
    assert!(narrow_undo.max_x() < narrow_dismiss.min_x());
    assert!(narrow_undo.intersection(&narrow_dismiss).is_none());
    assert!(narrow_undo.intersection(&narrow_msg).is_none());
    assert!(narrow_dismiss.intersection(&narrow_msg).is_none());
    assert!(narrow_dismiss.max_y() <= narrow_frame.max_y());

    // Very narrow with longer action label: stacked vertically above Dismiss.
    let vertical_toast = ToastContent::new(
        "Toast",
        Toast::new("Item archived", NoticeTone::Info, 5000),
        DISMISS_ID,
    )
    .unwrap()
    .with_action("Undo Last Change", UNDO_ID)
    .unwrap();
    let vertical_size = ToastView::measure_with_action(
        &mut text,
        "Item archived",
        Some("Undo Last Change"),
        180.0,
        proposal::TextRole::UiBody,
    );
    let mut vertical_host =
        ContentHost::with_actions(Content::new(TOAST_ID, vertical_toast)).unwrap();
    render_toast(
        &mut vertical_host,
        &mut text,
        vertical_size.width,
        vertical_size.height,
    );
    let v_toast = vertical_host
        .get(TOAST_ID)
        .unwrap()
        .component::<ToastContent>()
        .unwrap();
    let v_frame = v_toast.layout().frame;
    let v_msg = v_toast.layout().content;
    let v_undo = vertical_host.get(UNDO_ID).unwrap().frame();
    let v_dismiss = vertical_host.get(DISMISS_ID).unwrap().frame();
    assert!(v_undo.min_y() > v_msg.max_y());
    assert!(v_dismiss.min_y() > v_undo.max_y());
    assert!(v_undo.intersection(&v_dismiss).is_none());
    assert!(v_dismiss.max_y() <= v_frame.max_y());
}

#[test]
fn hover_over_undo_pauses_countdown_and_tab_order_is_undo_then_dismiss() {
    let mut host = make_toast_with_undo();
    let mut text = TestText::default();

    let targets: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(targets, vec![UNDO_ID, DISMISS_ID]);

    // Tab order: Undo -> Dismiss -> back to Undo on Shift+Tab.
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Tab { reverse: false },
            down: true,
        })
        .consumed
    );
    assert_eq!(host.focused(), Some(UNDO_ID));
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Tab { reverse: false },
            down: true,
        })
        .consumed
    );
    assert_eq!(host.focused(), Some(DISMISS_ID));
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Tab { reverse: true },
            down: true,
        })
        .consumed
    );
    assert_eq!(host.focused(), Some(UNDO_ID));

    // Semantics expose both Undo and Dismiss as Button roles.
    let semantics = host.semantics();
    let undo_sem = semantics.iter().find(|n| n.id == UNDO_ID).unwrap();
    let dismiss_sem = semantics.iter().find(|n| n.id == DISMISS_ID).unwrap();
    assert_eq!(undo_sem.semantics.role, ContentRole::Button);
    assert_eq!(undo_sem.semantics.name, "Undo");
    assert_eq!(dismiss_sem.semantics.role, ContentRole::Button);
    assert_eq!(dismiss_sem.semantics.name, "Dismiss");

    // Hovering over Undo bubbles PointerMove to ToastContent and pauses expiration.
    let undo_center = host.get(UNDO_ID).unwrap().frame().center();
    host.event(&ContentEvent::PointerMove(undo_center));
    assert!(
        host.get(TOAST_ID)
            .unwrap()
            .component::<ToastContent>()
            .unwrap()
            .model()
            .paused
    );

    text.now = Duration::from_millis(10_000);
    render_toast(&mut host, &mut text, 420.0, 120.0);
    {
        let toast = host
            .get(TOAST_ID)
            .unwrap()
            .component::<ToastContent>()
            .unwrap();
        assert!(toast.model().visible);
        assert_eq!(toast.model().remaining_ms(), 5000);
    }

    // Moving outside unpauses.
    host.event(&ContentEvent::PointerMove(Point::new(900.0, 900.0)));
    assert!(
        !host
            .get(TOAST_ID)
            .unwrap()
            .component::<ToastContent>()
            .unwrap()
            .model()
            .paused
    );
}

#[test]
fn undo_activates_via_pointer_keyboard_and_accessibility_press() {
    // 1. Pointer activation
    {
        let mut host = make_toast_with_undo();
        let undo_center = host.get(UNDO_ID).unwrap().frame().center();
        let down = host.event(&ContentEvent::PointerDown(undo_center));
        assert!(down.consumed);
        assert_eq!(host.pointer_capture().map(|v| v.0), Some(UNDO_ID));
        let up = host.event(&ContentEvent::PointerUp(undo_center));
        assert!(up.activated);

        assert_eq!(
            host.drain_actions(),
            vec![ContentAction {
                target: UNDO_ID,
                kind: ContentActionKind::Activate,
                source: ContentActionSource::Pointer,
            }]
        );
        let toast = host
            .get_mut(TOAST_ID)
            .unwrap()
            .component_mut::<ToastContent>()
            .unwrap();
        assert!(!toast.model().visible);
        assert!(toast.action_activated());
        assert!(toast.take_action_activated());
        assert!(!toast.action_activated());
    }

    // 2. Keyboard activation (Enter and Space)
    for key in [ControlKey::Enter, ControlKey::Space] {
        let mut host = make_toast_with_undo();
        assert!(
            host.event(&ContentEvent::Key {
                key: ControlKey::Tab { reverse: false },
                down: true,
            })
            .consumed
        );
        assert_eq!(host.focused(), Some(UNDO_ID));
        let res = if key == ControlKey::Enter {
            host.event(&ContentEvent::Key { key, down: true })
        } else {
            let down = host.event(&ContentEvent::Key { key, down: true });
            assert!(down.consumed);
            assert!(!down.activated);
            host.event(&ContentEvent::Key { key, down: false })
        };
        assert!(res.activated);
        assert_eq!(
            host.drain_actions(),
            vec![ContentAction {
                target: UNDO_ID,
                kind: ContentActionKind::Activate,
                source: ContentActionSource::Keyboard,
            }]
        );
        let toast = host
            .get_mut(TOAST_ID)
            .unwrap()
            .component_mut::<ToastContent>()
            .unwrap();
        assert!(!toast.model().visible);
        assert!(toast.action_activated());
        assert!(toast.take_action_activated());
        assert!(!toast.action_activated());
    }

    // 3. Accessibility Press activation
    {
        let mut host = make_toast_with_undo();
        let res = host.accessibility_action(UNDO_ID, None, AccessibilityAction::Press);
        assert!(res.activated);
        assert_eq!(
            host.drain_actions(),
            vec![ContentAction {
                target: UNDO_ID,
                kind: ContentActionKind::Activate,
                source: ContentActionSource::Accessibility,
            }]
        );
        let toast = host
            .get_mut(TOAST_ID)
            .unwrap()
            .component_mut::<ToastContent>()
            .unwrap();
        assert!(!toast.model().visible);
        assert!(toast.action_activated());
        assert!(toast.take_action_activated());
        assert!(!toast.action_activated());
    }
}

#[test]
fn flip_transition_integration_converges_and_cancels_cleanly() {
    let first = FlipRect::new(20.0, 40.0, 120.0, 44.0);
    let last = FlipRect::new(220.0, 120.0, 240.0, 88.0);
    let mut flip = FlipTransition::new(first).unwrap();
    assert_eq!(flip.invert_delta(), FlipDelta::IDENTITY);

    flip.retarget(last, presets::geometry(), Duration::ZERO, false)
        .unwrap();
    assert!(flip.needs_animation());
    assert!(!flip.invert_delta().is_identity(1e-3));

    let mid = flip.advance(Duration::from_millis(60)).unwrap();
    assert!(mid.x > first.x && mid.x < last.x);
    let held = flip
        .cancel(CancelBehavior::Hold, Duration::from_millis(60))
        .unwrap();
    assert_eq!(held, mid);
    assert!(!flip.needs_animation());
    assert!(flip.invert_delta().is_identity(1e-9));
}
