use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ScrollArea, ScrollSnapAxis, ScrollSnapPolicy,
    composition::{
        ComponentId, Content, ContentEvent, ContentHost, InputModifiers, PointerButton,
        PointerEvent, PointerPhase, SliderContent,
    },
    extended::Slider,
    layout_view::SliderView,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct NoopText;

impl ButtonTextRenderer for NoopText {
    fn measure(&mut self, s: &str, _: proposal::TextRole, _: f32) -> Size {
        Size::new(s.len() as f32 * 8.0, 16.0)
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

fn x_for_value(track: Rect, value: f64, min: f64, max: f64) -> f32 {
    let t = ((value - min) / (max - min)) as f32;
    track.min_x() + t * track.size.width
}

#[test]
fn scroll_snap_none_preserves_arbitrary_offsets() {
    let mut scroll = ScrollArea::default();
    scroll.layout(Size::new(100.0, 100.0), Size::new(100.0, 600.0));
    assert_eq!(
        scroll.scroll_snap(),
        (&ScrollSnapAxis::none(), &ScrollSnapAxis::none())
    );
    assert_eq!(ScrollSnapAxis::none().resolve(137.0, 500.0), None);

    assert!(scroll.wheel(0.0, 137.0, true, true, true, false));
    assert_eq!(scroll.offset.y, 137.0);
    assert!(!scroll.needs_animation());
    assert!(!scroll.tick(1.0 / 60.0));
    assert_eq!(scroll.offset.y, 137.0);
}

#[test]
fn scroll_snap_interval_mandatory_and_proximity_smooth_settle() {
    let mandatory = ScrollSnapAxis::interval(ScrollSnapPolicy::Mandatory, 100.0);
    assert_eq!(mandatory.resolve(130.0, 450.0), Some(100.0));
    assert_eq!(mandatory.resolve(430.0, 450.0), Some(450.0));
    assert_eq!(mandatory.resolve(100.3, 450.0), None);

    let mut scroll = ScrollArea::default();
    scroll.layout(Size::new(100.0, 100.0), Size::new(100.0, 550.0));
    scroll.set_scroll_snap(ScrollSnapAxis::none(), mandatory);

    scroll.wheel(0.0, 130.0, true, true, true, false);
    assert_eq!(scroll.offset.y, 130.0);
    assert!(scroll.needs_animation());

    for _ in 0..120 {
        if !scroll.needs_animation() {
            break;
        }
        scroll.tick(1.0 / 60.0);
    }
    assert!(!scroll.needs_animation());
    assert!((scroll.offset.y - 100.0).abs() <= 0.5);

    let proximity =
        ScrollSnapAxis::interval(ScrollSnapPolicy::Proximity, 100.0).with_proximity(20.0);
    scroll.set_scroll_snap(ScrollSnapAxis::none(), proximity);

    // Distance 50pt > 20pt proximity threshold -> stays put.
    scroll.wheel(0.0, 50.0, true, true, true, false);
    assert!(!scroll.needs_animation());
    assert!((scroll.offset.y - 150.0).abs() <= 0.5);

    // Scroll to ~185pt (15pt from 200pt <= 20pt) -> snaps smoothly to 200pt.
    scroll.wheel(0.0, 35.0, true, true, true, false);
    assert!(scroll.needs_animation());
    for _ in 0..120 {
        if !scroll.needs_animation() {
            break;
        }
        scroll.tick(1.0 / 60.0);
    }
    assert!(!scroll.needs_animation());
    assert!((scroll.offset.y - 200.0).abs() <= 0.5);
}

#[test]
fn scroll_snap_points_and_os_momentum_preemption() {
    let points = ScrollSnapAxis::points(ScrollSnapPolicy::Mandatory, [40.0, 180.0, 420.0, 999.0]);
    assert_eq!(points.resolve(150.0, 500.0), Some(180.0));
    assert_eq!(points.resolve(480.0, 500.0), Some(500.0));

    let mut scroll = ScrollArea::default();
    scroll.layout(Size::new(100.0, 100.0), Size::new(100.0, 600.0));
    scroll.set_scroll_snap(ScrollSnapAxis::none(), points);

    // Finger release starts snap toward 180.
    scroll.wheel(0.0, 150.0, true, true, true, false);
    assert!(scroll.needs_animation());
    scroll.tick(1.0 / 120.0);

    // OS momentum arrives and pre-empts snap_animation (must NOT be ignored).
    assert!(scroll.wheel(0.0, 200.0, true, false, false, true));
    assert!(scroll.offset.y > 300.0);

    // Momentum ends around ~350pt; snap settles to nearest point (420pt).
    scroll.wheel(0.0, 0.0, true, false, true, true);
    assert!(scroll.needs_animation());
    for _ in 0..120 {
        if !scroll.needs_animation() {
            break;
        }
        scroll.tick(1.0 / 60.0);
    }
    assert!(!scroll.needs_animation());
    assert!((scroll.offset.y - 420.0).abs() <= 0.5);
}

#[test]
fn scroll_snap_thumb_drag_and_reduced_motion() {
    let mut scroll = ScrollArea::default();
    scroll.layout(Size::new(100.0, 100.0), Size::new(100.0, 600.0));
    scroll.set_scroll_snap(
        ScrollSnapAxis::none(),
        ScrollSnapAxis::interval(ScrollSnapPolicy::Mandatory, 100.0),
    );

    let track = Rect::new(95.0, 0.0, 5.0, 100.0);
    let thumb_center = scroll.thumb(true, track, 20.0).center();
    assert!(scroll.pointer_down(thumb_center, true, track, 20.0));
    // Track height = 100, thumb height = 20, travel = 80, limit = 500 -> 130/500 * 80 = 20.8pt.
    assert!(scroll.pointer_drag(
        Point::new(thumb_center.x, thumb_center.y + 20.8),
        track,
        20.0
    ));
    assert!((scroll.offset.y - 130.0).abs() < 0.5);

    scroll.pointer_up();
    assert!(scroll.needs_animation());

    // Enabling reduced_motion finishes any in-flight snap immediately.
    assert!(scroll.set_reduced_motion(true));
    assert!(!scroll.needs_animation());
    assert_eq!(scroll.offset.y, 100.0);

    // Subsequent gestures snap instantaneously without animating.
    scroll.wheel(0.0, 135.0, true, true, true, false);
    assert!(!scroll.needs_animation());
    assert_eq!(scroll.offset.y, 200.0);
}

#[test]
fn slider_view_magnetic_detents_trigger_retrigger_and_shift_bypass() {
    let palette = Palette::from(Theme::LIGHT);
    let mut model = Slider::new(0.0, 0.0, 100.0, 0.5).unwrap();
    let mut view = SliderView::new();
    view.set_detents([50.0, 25.0, 50.0 + 1e-11, f64::NAN], 4.0);
    assert_eq!(view.detents(), &[25.0, 50.0]);
    assert_eq!(view.detent_radius(), 4.0);

    let layout = view.render(
        &mut Scene::new(),
        model,
        Rect::new(0.0, 0.0, 200.0, 32.0),
        None,
        palette,
    );
    let track = layout.track;
    let cy = track.center().y;

    // Pointer down within detent radius of 25.0 snaps and fires once.
    assert!(view.pointer_down(
        Point::new(x_for_value(track, 23.0, 0.0, 100.0), cy),
        &mut model
    ));
    assert_eq!(model.value(), 25.0);
    assert_eq!(view.active_detent(), Some(25.0));
    assert_eq!(view.take_detent_triggered(), Some(25.0));
    assert_eq!(view.take_detent_triggered(), None);

    // Dragging within the same detent radius holds the snap and does not re-trigger.
    view.pointer_move_with_precision(
        Point::new(x_for_value(track, 27.0, 0.0, 100.0), cy),
        &mut model,
        false,
    );
    assert_eq!(model.value(), 25.0);
    assert_eq!(view.take_detent_triggered(), None);

    // Exiting radius releases the detent.
    view.pointer_move_with_precision(
        Point::new(x_for_value(track, 35.0, 0.0, 100.0), cy),
        &mut model,
        false,
    );
    assert_eq!(model.value(), 35.0);
    assert_eq!(view.active_detent(), None);
    assert_eq!(view.take_detent_triggered(), None);

    // Re-entering radius snaps and re-triggers.
    view.pointer_move_with_precision(
        Point::new(x_for_value(track, 26.5, 0.0, 100.0), cy),
        &mut model,
        false,
    );
    assert_eq!(model.value(), 25.0);
    assert_eq!(view.active_detent(), Some(25.0));
    assert_eq!(view.take_detent_triggered(), Some(25.0));

    // Move to 45.5 (just outside radius 4.0 of 50.0), then Shift fine-scrub into 48.0.
    view.pointer_move_with_precision(
        Point::new(x_for_value(track, 45.5, 0.0, 100.0), cy),
        &mut model,
        false,
    );
    assert_eq!(model.value(), 45.5);
    assert_eq!(view.active_detent(), None);

    let fine_x = x_for_value(track, 45.5, 0.0, 100.0) + 0.25 * track.size.width;
    view.pointer_move_with_precision(Point::new(fine_x, cy), &mut model, true);
    assert_eq!(model.value(), 48.0);
    assert_eq!(view.active_detent(), None);
    assert_eq!(view.take_detent_triggered(), None);

    assert!(view.cancel());
    assert_eq!(view.active_detent(), None);
}

#[test]
fn slider_content_forwards_magnetic_detents_and_shift_bypass() {
    let slider = SliderContent::new("Gain", Slider::new(0.0, 0.0, 100.0, 0.25).unwrap())
        .with_detents([50.0], 4.0);
    assert_eq!(slider.detents(), &[50.0]);

    let mut host = ContentHost::new(Content::new(ComponentId(1), slider)).unwrap();
    let frame = Rect::new(0.0, 0.0, 200.0, 40.0);
    host.render(
        &mut Scene::new(),
        &mut NoopText,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();

    let track = host
        .get(ComponentId(1))
        .unwrap()
        .component::<SliderContent>()
        .unwrap()
        .view()
        .layout()
        .track;
    let cy = track.center().y;

    let send_pointer = |host: &mut ContentHost, x: f32, phase: PointerPhase, shift: bool| {
        host.event(&ContentEvent::Pointer(PointerEvent {
            position: Point::new(x, cy),
            phase,
            button: Some(PointerButton::Primary),
            modifiers: InputModifiers {
                shift,
                ..Default::default()
            },
            click_count: 1,
        }))
    };

    // Down near 50.0 snaps and triggers detent once.
    assert!(
        send_pointer(
            &mut host,
            x_for_value(track, 48.0, 0.0, 100.0),
            PointerPhase::Down,
            false
        )
        .consumed
    );
    {
        let content = host
            .get_mut(ComponentId(1))
            .unwrap()
            .component_mut::<SliderContent>()
            .unwrap();
        assert_eq!(content.value(), 50.0);
        assert_eq!(content.take_detent_triggered(), Some(50.0));
        assert_eq!(content.take_detent_triggered(), None);
    }

    // Drag outside radius then back in re-triggers detent.
    send_pointer(
        &mut host,
        x_for_value(track, 30.0, 0.0, 100.0),
        PointerPhase::Drag,
        false,
    );
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<SliderContent>()
            .unwrap()
            .value(),
        30.0
    );
    send_pointer(
        &mut host,
        x_for_value(track, 52.0, 0.0, 100.0),
        PointerPhase::Drag,
        false,
    );
    {
        let content = host
            .get_mut(ComponentId(1))
            .unwrap()
            .component_mut::<SliderContent>()
            .unwrap();
        assert_eq!(content.value(), 50.0);
        assert_eq!(content.take_detent_triggered(), Some(50.0));
    }

    // Drag to 45.5, then Shift-drag to 48.0 bypasses magnetic snap.
    send_pointer(
        &mut host,
        x_for_value(track, 45.5, 0.0, 100.0),
        PointerPhase::Drag,
        false,
    );
    let fine_x = x_for_value(track, 45.5, 0.0, 100.0) + 0.25 * track.size.width;
    send_pointer(&mut host, fine_x, PointerPhase::Drag, true);
    {
        let content = host
            .get_mut(ComponentId(1))
            .unwrap()
            .component_mut::<SliderContent>()
            .unwrap();
        assert_eq!(content.value(), 48.0);
        assert_eq!(content.take_detent_triggered(), None);
    }
}
