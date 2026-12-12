use std::{rc::Rc, time::Duration};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlMotionContext, ScrollArea, ScrollRevealOptions,
    TextSurface, TextSurfaceHost, TextSurfaceTextRenderer,
    composition::*,
    extended::{Switch, Tooltip},
    feedback_view::TooltipView,
    layout_view::SwitchView,
};
use tekes_ui_scene::{Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{GraphemeSpan, Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

#[derive(Default)]
struct ClockText {
    now: Duration,
    reduced_motion: bool,
    clockless: bool,
    frame_requests: usize,
    drawn: Vec<(String, Rect)>,
}

impl ClockText {
    fn clocked(ms: u64, reduced_motion: bool) -> Self {
        Self {
            now: Duration::from_millis(ms),
            reduced_motion,
            clockless: false,
            frame_requests: 0,
            drawn: Vec::new(),
        }
    }

    fn clockless() -> Self {
        Self {
            clockless: true,
            ..Self::default()
        }
    }

    fn shape_paragraph(text: &str, role: proposal::TextRole, max_width: Option<f32>) -> Paragraph {
        let char_w = 8.0_f64;
        let line_h = f64::from(role.style().line_height);
        let max_w = max_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(f64::MAX, f64::from);
        let mut lines = Vec::new();
        let mut offset = 0usize;
        let mut max_line_w = 0.0_f64;
        let parts: Vec<&str> = text.split('\n').collect();
        let last_idx = parts.len().saturating_sub(1);
        for (index, part) in parts.iter().enumerate() {
            let has_newline = index < last_idx;
            let part_end = offset + part.len();
            let next_offset = if has_newline { part_end + 1 } else { part_end };
            let mut carets = Vec::new();
            let mut graphemes = Vec::new();
            for (i, ch) in part.char_indices() {
                let g_start = offset + i;
                let g_end = g_start + ch.len_utf8();
                let x_start = (i as f64 * char_w).min(max_w);
                let x_end = ((i + 1) as f64 * char_w).min(max_w);
                carets.push((g_start, x_start));
                graphemes.push(GraphemeSpan {
                    start: g_start,
                    end: g_end,
                    x_start,
                    x_end,
                });
            }
            let width = (part.chars().count() as f64 * char_w).min(max_w);
            max_line_w = max_line_w.max(width);
            carets.push((part_end, width));
            let top = index as f64 * line_h;
            lines.push(Line {
                index,
                utf16: offset..next_offset,
                bytes: offset..next_offset,
                ascent: line_h * 0.8,
                descent: line_h * 0.2,
                leading: 0.0,
                height: line_h,
                top,
                baseline_y: top + line_h * 0.8,
                width,
                width_trimmed: width,
                runs: Vec::new(),
                carets,
                graphemes,
                has_newline,
            });
            offset = next_offset;
        }
        let total_height = lines.len().max(1) as f64 * line_h;
        Paragraph {
            lines,
            height: total_height,
            width: max_line_w,
            default_line_height: line_h,
            fonts: Vec::new(),
            utf16_len: text.encode_utf16().count(),
        }
    }
}

impl TextSurfaceTextRenderer for ClockText {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
}

impl TextSurfaceHost for ClockText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        Rc::new(Self::shape_paragraph(text, role, width))
    }
}

impl ButtonTextRenderer for ClockText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }

    fn motion_context(&self) -> Option<ControlMotionContext> {
        (!self.clockless).then_some(ControlMotionContext {
            now: self.now,
            reduced_motion: self.reduced_motion,
        })
    }

    fn request_animation_frame(&mut self) {
        self.frame_requests += 1;
    }

    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let lines: Vec<&str> = text.split('\n').collect();
        let longest = lines
            .iter()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        Size::new(
            (longest as f32 * 8.0).min(max_width),
            lines.len().max(1) as f32 * role.style().line_height,
        )
    }

    fn draw(
        &mut self,
        _scene: &mut Scene,
        text: &str,
        _role: proposal::TextRole,
        rect: Rect,
        _align: ButtonTextAlign,
        _ink: Rgba,
    ) {
        self.drawn.push((text.to_owned(), rect));
    }
}

fn palette() -> Palette {
    Palette::from(Theme::LIGHT)
}

fn render_host(host: &mut ContentHost, text: &mut dyn ButtonTextRenderer, bounds: Rect) -> Scene {
    let mut scene = Scene::new();
    host.render(&mut scene, text, bounds, bounds, palette())
        .unwrap();
    scene
}

fn menu_part(host: &ContentHost, menu_id: ComponentId, name: &str) -> SemanticPart {
    host.get(menu_id)
        .unwrap()
        .component::<MenuContent>()
        .unwrap()
        .semantic_parts()
        .into_iter()
        .find(|part| part.semantics.name == name)
        .unwrap_or_else(|| panic!("missing menu semantic part {name:?}"))
}

fn menu_has_part(host: &ContentHost, menu_id: ComponentId, name: &str) -> bool {
    host.get(menu_id)
        .unwrap()
        .component::<MenuContent>()
        .unwrap()
        .semantic_parts()
        .into_iter()
        .any(|part| part.semantics.name == name)
}

// ---------------------------------------------------------------------------
// #476: Safe triangle corridor + ~150ms hover/retire dwell + clockless fallback
// ---------------------------------------------------------------------------

#[test]
fn submenu_safe_triangle_preserves_open_child_and_non_safe_zone_dwell_switches() {
    const ROOT: ComponentId = ComponentId(47601);
    const MENU: ComponentId = ComponentId(47602);

    let mut menu = MenuContent::new("Actions", Vec::new());
    menu.set_entries(vec![
        MenuEntry::submenu(
            "sort",
            "Sort by",
            vec![
                MenuEntry::item("recent", "Recent"),
                MenuEntry::item("name", "Name"),
                MenuEntry::item("size", "Size"),
                MenuEntry::item("kind", "Kind"),
                MenuEntry::item("date", "Date Added"),
            ],
        ),
        MenuEntry::submenu(
            "group",
            "Group by",
            vec![MenuEntry::item("folder", "Primary Folder")],
        ),
        MenuEntry::item("other", "Other Action"),
    ])
    .unwrap();

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(0.0, vec![Content::new(MENU, menu)]),
    ))
    .unwrap();
    let bounds = Rect::new(0.0, 0.0, 480.0, 320.0);
    let mut text = ClockText::clocked(0, false);
    render_host(&mut host, &mut text, bounds);

    assert!(
        host.accessibility_action(MENU, None, AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut host, &mut text, bounds);

    // Hover "Sort by" -> submenu opens immediately.
    let sort_frame = menu_part(&host, MENU, "Sort by").frame;
    let sort_origin = Point::new(sort_frame.min_x() + 12.0, sort_frame.center().y);
    host.event(&ContentEvent::PointerMove(sort_origin));
    text.now = Duration::from_millis(10);
    render_host(&mut host, &mut text, bounds);
    assert!(menu_has_part(&host, MENU, "Recent"));

    // Move diagonally through the safe-triangle corridor over "Group by" toward
    // the lower-left edge of the open "Sort by" submenu.
    let group_frame = menu_part(&host, MENU, "Group by").frame;
    let recent_frame = menu_part(&host, MENU, "Recent").frame;
    let corridor_point = Point::new(group_frame.max_x() - 10.0, group_frame.center().y);
    host.event(&ContentEvent::PointerMove(corridor_point));
    text.now = Duration::from_millis(60);
    render_host(&mut host, &mut text, bounds);
    assert!(
        menu_has_part(&host, MENU, "Recent"),
        "safe triangle traversal must keep open submenu alive"
    );
    assert!(
        !menu_has_part(&host, MENU, "Primary Folder"),
        "safe triangle traversal must not prematurely switch to sibling submenu"
    );

    // Entering the open submenu keeps it open without retiring.
    host.event(&ContentEvent::PointerMove(recent_frame.center()));
    text.now = Duration::from_millis(90);
    render_host(&mut host, &mut text, bounds);
    assert!(menu_has_part(&host, MENU, "Recent"));

    // Now move onto "Other Action" at the far left edge (outside the safe triangle)
    // and verify it waits for the ~150ms dwell before retiring/switching.
    let other_frame = menu_part(&host, MENU, "Other Action").frame;
    let non_safe_point = Point::new(other_frame.min_x() + 4.0, other_frame.center().y);
    host.event(&ContentEvent::PointerMove(non_safe_point));
    text.now = Duration::from_millis(120);
    render_host(&mut host, &mut text, bounds);
    assert!(
        menu_has_part(&host, MENU, "Recent"),
        "non-safe-zone dwell below 150ms must not snap immediately"
    );

    // Advancing past the 150ms dwell threshold retires the old submenu.
    text.now = Duration::from_millis(260);
    render_host(&mut host, &mut text, bounds);
    assert!(
        !menu_has_part(&host, MENU, "Recent"),
        "exceeding hover dwell outside safe triangle must retire submenu"
    );

    // Clockless hosts (motion_context == None) degrade cleanly to immediate switch.
    let mut clockless_menu = MenuContent::new("Actions", Vec::new());
    clockless_menu
        .set_entries(vec![
            MenuEntry::submenu("sort", "Sort by", vec![MenuEntry::item("recent", "Recent")]),
            MenuEntry::submenu(
                "group",
                "Group by",
                vec![MenuEntry::item("folder", "Primary Folder")],
            ),
        ])
        .unwrap();
    let mut clockless_host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(0.0, vec![Content::new(MENU, clockless_menu)]),
    ))
    .unwrap();
    let mut clockless = ClockText::clockless();
    render_host(&mut clockless_host, &mut clockless, bounds);
    clockless_host.accessibility_action(MENU, None, AccessibilityAction::Press);
    render_host(&mut clockless_host, &mut clockless, bounds);
    clockless_host.event(&ContentEvent::PointerMove(
        menu_part(&clockless_host, MENU, "Sort by").frame.center(),
    ));
    render_host(&mut clockless_host, &mut clockless, bounds);
    assert!(menu_has_part(&clockless_host, MENU, "Recent"));
    clockless_host.event(&ContentEvent::PointerMove(
        menu_part(&clockless_host, MENU, "Group by").frame.center(),
    ));
    render_host(&mut clockless_host, &mut clockless, bounds);
    assert!(!menu_has_part(&clockless_host, MENU, "Recent"));
    assert!(menu_has_part(&clockless_host, MENU, "Primary Folder"));
}

// ---------------------------------------------------------------------------
// #476: Popup outside Scroll containment (MenuContent / SelectContent / ComboBoxContent)
// ---------------------------------------------------------------------------

#[test]
fn open_dropdown_overlays_block_outside_scroll_on_background_scroll_content() {
    const ROOT: ComponentId = ComponentId(47610);
    const SCROLL: ComponentId = ComponentId(47611);
    const STACK: ComponentId = ComponentId(47612);
    const CONTROL: ComponentId = ComponentId(47613);
    const FILLER: ComponentId = ComponentId(47614);

    let wrap_in_scroll = |control: Content| {
        let scroll = ScrollContent::new(
            ScrollArea::default(),
            Content::new(
                STACK,
                StackContent::vertical(
                    8.0,
                    vec![
                        control,
                        Content::new(FILLER, TextContent::new("Line\n".repeat(40))),
                    ],
                ),
            ),
        )
        .with_viewport_height(Some(140.0));
        ContentHost::new(Content::new(
            ROOT,
            StackContent::vertical(0.0, vec![Content::new(SCROLL, scroll)]),
        ))
        .unwrap()
    };

    let bounds = Rect::new(0.0, 0.0, 360.0, 400.0);
    let mut text = ClockText::clockless();

    // 1. MenuContent
    let mut menu_host = wrap_in_scroll(Content::new(
        CONTROL,
        MenuContent::new("Menu", vec!["One".into(), "Two".into()]),
    ));
    render_host(&mut menu_host, &mut text, bounds);
    assert!(menu_host.focus(Some(CONTROL), true));
    assert!(
        menu_host
            .accessibility_action(CONTROL, None, AccessibilityAction::SetExpanded(true))
            .consumed
    );
    render_host(&mut menu_host, &mut text, bounds);
    let outside = Point::new(320.0, 130.0);
    let resp = menu_host.event(&ContentEvent::Scroll {
        position: outside,
        delta: Point::new(0.0, 80.0),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.0,
    });
    assert!(resp.consumed);
    assert_eq!(
        menu_host
            .get(SCROLL)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        Point::default(),
        "MenuContent open popup must block outside Scroll"
    );

    // 2. SelectContent
    let mut select_host = wrap_in_scroll(Content::new(
        CONTROL,
        SelectContent::new("Select", vec!["Alpha".into(), "Beta".into()]),
    ));
    render_host(&mut select_host, &mut text, bounds);
    assert!(select_host.focus(Some(CONTROL), true));
    assert!(
        select_host
            .accessibility_action(CONTROL, None, AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut select_host, &mut text, bounds);
    let resp = select_host.event(&ContentEvent::Scroll {
        position: outside,
        delta: Point::new(0.0, 80.0),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.0,
    });
    assert!(resp.consumed);
    assert_eq!(
        select_host
            .get(SCROLL)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        Point::default(),
        "SelectContent open popup must block outside Scroll"
    );

    // 3. ComboBoxContent
    let mut combo_host = wrap_in_scroll(Content::new(
        CONTROL,
        ComboBoxContent::new("Combo", vec!["Apple".into(), "Apricot".into()]),
    ));
    render_host(&mut combo_host, &mut text, bounds);
    assert!(combo_host.focus(Some(CONTROL), true));
    assert!(
        combo_host
            .accessibility_action(CONTROL, None, AccessibilityAction::SetExpanded(true))
            .consumed
    );
    render_host(&mut combo_host, &mut text, bounds);
    let resp = combo_host.event(&ContentEvent::Scroll {
        position: outside,
        delta: Point::new(0.0, 80.0),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.0,
    });
    assert!(resp.consumed);
    assert_eq!(
        combo_host
            .get(SCROLL)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        Point::default(),
        "ComboBoxContent open popup must block outside Scroll"
    );
}

// ---------------------------------------------------------------------------
// #476: Nested ScrollContent momentum & gesture containment at boundary
// ---------------------------------------------------------------------------

#[test]
fn nested_scroll_content_contains_momentum_and_active_gesture_at_boundary() {
    const ROOT: ComponentId = ComponentId(47620);
    const OUTER_STACK: ComponentId = ComponentId(47622);
    const INNER: ComponentId = ComponentId(47623);
    const INNER_TEXT: ComponentId = ComponentId(47624);
    const OUTER_TEXT: ComponentId = ComponentId(47625);

    let inner = ScrollContent::new(
        ScrollArea::default(),
        Content::new(INNER_TEXT, TextContent::new("Inner\n".repeat(40))),
    )
    .with_viewport_height(Some(80.0));
    let outer = ScrollContent::new(
        ScrollArea::default(),
        Content::new(
            OUTER_STACK,
            StackContent::vertical(
                8.0,
                vec![
                    Content::new(INNER, inner),
                    Content::new(OUTER_TEXT, TextContent::new("Outer\n".repeat(60))),
                ],
            ),
        ),
    )
    .with_viewport_height(Some(160.0));

    let mut host = ContentHost::new(Content::new(ROOT, outer)).unwrap();
    let mut text = ClockText::clocked(0, true);
    let bounds = Rect::new(0.0, 0.0, 320.0, 160.0);
    render_host(&mut host, &mut text, bounds);

    let inner_center = host.get(INNER).unwrap().frame().center();
    let inner_max = host
        .get(INNER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .max_offset()
        .y;
    assert!(inner_max > 0.0);

    // Active gesture starts inside inner, reaches bottom, ends, and emits momentum.
    let r1 = host.event(&ContentEvent::Scroll {
        position: inner_center,
        delta: Point::new(0.0, inner_max),
        precise: true,
        begin: true,
        end: false,
        momentum: false,
        time: 1.0,
    });
    assert!(r1.consumed);
    let r_end = host.event(&ContentEvent::Scroll {
        position: inner_center,
        delta: Point::new(0.0, 0.0),
        precise: true,
        begin: false,
        end: true,
        momentum: false,
        time: 1.02,
    });
    assert!(
        r_end.consumed,
        "gesture end on owning inner ScrollContent must stay contained"
    );
    let r_mom = host.event(&ContentEvent::Scroll {
        position: inner_center,
        delta: Point::new(0.0, 120.0),
        precise: true,
        begin: false,
        end: false,
        momentum: true,
        time: 1.04,
    });
    assert!(
        r_mom.consumed,
        "momentum fling reaching inner boundary must be consumed"
    );
    assert_eq!(
        host.get(ROOT)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        Point::default(),
        "inner momentum fling must never leak into outer ScrollContent"
    );

    // Direct standalone momentum packet at inner boundary must also be contained.
    let r_mom_direct = host.event(&ContentEvent::Scroll {
        position: inner_center,
        delta: Point::new(0.0, 80.0),
        precise: true,
        begin: false,
        end: true,
        momentum: true,
        time: 2.0,
    });
    assert!(r_mom_direct.consumed);
    assert_eq!(
        host.get(ROOT)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        Point::default()
    );
}

// ---------------------------------------------------------------------------
// #477: TextContent::measure first_baseline + StackContent TEXT_ROW alignment
// ---------------------------------------------------------------------------

#[test]
fn stack_content_text_row_aligns_mixed_font_sizes_on_first_baseline() {
    struct BaselineText;
    impl ButtonTextRenderer for BaselineText {
        fn measure(&mut self, value: &str, role: proposal::TextRole, max_width: f32) -> Size {
            let (cw, h) = match role {
                proposal::TextRole::UiHeading => (12.0, 28.0),
                proposal::TextRole::UiCaption => (6.0, 16.0),
                _ => (8.0, 20.0),
            };
            Size::new((value.chars().count() as f32 * cw).min(max_width), h)
        }
        fn first_baseline(
            &mut self,
            _text: &str,
            role: proposal::TextRole,
            _max_width: f32,
        ) -> Option<f32> {
            Some(match role {
                proposal::TextRole::UiHeading => 22.0,
                proposal::TextRole::UiCaption => 12.0,
                _ => 15.0,
            })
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

    const ROOT: ComponentId = ComponentId(47701);
    const HEAD: ComponentId = ComponentId(47702);
    const CAP: ComponentId = ComponentId(47703);

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::horizontal(
            8.0,
            vec![
                Content::new(HEAD, TextContent::heading("Heading")),
                Content::new(CAP, TextContent::caption("caption")),
            ],
        ),
    ))
    .unwrap();
    let mut text = BaselineText;
    let bounds = Rect::new(0.0, 0.0, 300.0, 60.0);
    render_host(&mut host, &mut text, bounds);

    let head_y = host.get(HEAD).unwrap().frame().min_y() + 22.0;
    let cap_y = host.get(CAP).unwrap().frame().min_y() + 12.0;
    assert!(
        (head_y - cap_y).abs() <= 0.5,
        "expected shared first baseline: head={head_y}, cap={cap_y}"
    );
}

// ---------------------------------------------------------------------------
// #479: Spring physics velocity continuity & OverlayPresence spatial emergence
// ---------------------------------------------------------------------------

#[test]
fn switch_thumb_and_scroll_reveal_preserve_velocity_and_snap_on_reduced_motion() {
    fn switch_thumb_x(scene: &Scene, frame: Rect) -> f32 {
        scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q)
                    if (q.rect.size.width - q.rect.size.height).abs() < 0.1
                        && q.rect.size.width < frame.size.width
                        && q.rect.min_x() >= frame.min_x() =>
                {
                    Some(q.rect.center().x)
                }
                _ => None,
            })
            .next_back()
            .expect("switch thumb quad")
    }

    let mut view = SwitchView::new();
    let mut model = Switch::default();
    let mut text = ClockText::clocked(0, false);
    let frame = Rect::new(0.0, 0.0, 180.0, 32.0);
    let mut scene = Scene::new();
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    let rest_x = switch_thumb_x(&scene, view.layout().frame());

    // Toggle ON -> advance 60ms mid-flight.
    let center = view.layout().frame().center();
    assert!(view.pointer_down(center, &model));
    view.pointer_up(center, &mut model);
    assert!(model.checked);
    text.now = Duration::from_millis(1);
    scene.clear();
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    assert!(view.tick(Duration::from_millis(60)));
    scene.clear();
    text.now = Duration::from_millis(61);
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    let mid_x = switch_thumb_x(&scene, view.layout().frame());
    assert!(mid_x > rest_x);

    // Reverse mid-flight: spring inherits positive velocity without snapping or jumping to rest.
    assert!(model.set(false));
    text.now = Duration::from_millis(62);
    scene.clear();
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    let at_reverse_x = switch_thumb_x(&scene, view.layout().frame());
    assert!(
        (at_reverse_x - mid_x).abs() < 2.0,
        "reversal must be position-continuous: mid={mid_x}, at_reverse={at_reverse_x}"
    );
    view.tick(Duration::from_millis(120));
    scene.clear();
    text.now = Duration::from_millis(182);
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    let settled_x = switch_thumb_x(&scene, view.layout().frame());
    assert!((settled_x - rest_x).abs() < 0.5);

    // Reduced motion completes immediately.
    assert!(model.set(true));
    text.reduced_motion = true;
    text.now = Duration::from_millis(200);
    scene.clear();
    view.render_labeled(&mut scene, &mut text, model, frame, None, palette(), "Sync");
    assert!(!view.needs_animation());
    assert!(switch_thumb_x(&scene, view.layout().frame()) > mid_x);

    // ScrollArea::reveal_with spring retargeting preserves smooth forward motion.
    let mut scroll = ScrollArea::default();
    scroll.layout(Size::new(200.0, 100.0), Size::new(200.0, 1200.0));
    let opts = ScrollRevealOptions::default();
    assert!(
        scroll
            .reveal_with(Rect::new(0.0, 500.0, 20.0, 20.0), opts)
            .unwrap()
            .animated
    );
    assert!(scroll.tick(0.02));
    let y1 = scroll.offset.y;
    assert!(y1 > 0.0);
    scroll
        .reveal_with(Rect::new(0.0, 900.0, 20.0, 20.0), opts)
        .unwrap();
    assert_eq!(scroll.offset.y, y1);
    assert!(scroll.tick(0.02));
    assert!(scroll.offset.y > y1);
    scroll.tick(1.5);
    assert_eq!(scroll.offset.y, 820.0);
    assert!(!scroll.needs_animation());
}

#[test]
fn overlay_presence_applies_spatial_emergence_when_animated_and_none_under_reduced_motion() {
    let anchor = Rect::new(24.0, 24.0, 120.0, 32.0);
    let viewport = Rect::new(0.0, 0.0, 360.0, 220.0);
    let mut view = TooltipView::default();
    let model = Tooltip {
        visible: true,
        text: "Details".into(),
    };
    let mut text = ClockText::clocked(0, false);

    let first_quad_min_y = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .find_map(|p| match p {
                Primitive::Quad(q) => Some(q.rect.min_y()),
                _ => None,
            })
            .expect("tooltip quad")
    };

    // Frame at t=0 -> settles at t=200ms. During entrance (t=16ms) it has a non-zero spatial offset.
    let mut s0 = Scene::new();
    view.render(
        &mut s0,
        &mut text,
        &model,
        anchor,
        Size::new(120.0, 36.0),
        viewport,
        None,
        palette(),
        proposal::TextRole::UiBody,
    );
    text.now = Duration::from_millis(16);
    let mut s_mid = Scene::new();
    view.render(
        &mut s_mid,
        &mut text,
        &model,
        anchor,
        Size::new(120.0, 36.0),
        viewport,
        None,
        palette(),
        proposal::TextRole::UiBody,
    );
    text.now = Duration::from_millis(200);
    let mut s_settled = Scene::new();
    view.render(
        &mut s_settled,
        &mut text,
        &model,
        anchor,
        Size::new(120.0, 36.0),
        viewport,
        None,
        palette(),
        proposal::TextRole::UiBody,
    );

    assert!(
        (first_quad_min_y(&s_mid) - first_quad_min_y(&s_settled)).abs() > 0.05,
        "animated OverlayPresence must emit spatial translation emergence"
    );

    // Under reduced_motion == true, frame 0 lands directly at settled geometry.
    let mut rm_view = TooltipView::default();
    let mut rm_text = ClockText::clocked(0, true);
    let mut s_rm = Scene::new();
    rm_view.render(
        &mut s_rm,
        &mut rm_text,
        &model,
        anchor,
        Size::new(120.0, 36.0),
        viewport,
        None,
        palette(),
        proposal::TextRole::UiBody,
    );
    assert_eq!(first_quad_min_y(&s_rm), first_quad_min_y(&s_settled));
}

// ---------------------------------------------------------------------------
// #481: TextSurface ~3.5pt drag dead zone + 2/3-click word/paragraph drag
// ---------------------------------------------------------------------------

fn make_two_line_paragraph(text: &str) -> Rc<Paragraph> {
    let split = text.find('\n').expect("newline") + 1;
    let lines_data = [(0, 0..split, 0.0), (1, split..text.len(), 20.0)];
    let lines = lines_data
        .into_iter()
        .map(|(index, range, top)| {
            let slice = &text[range.clone()];
            let mut carets = Vec::new();
            let mut graphemes = Vec::new();
            for (i, _) in slice.char_indices() {
                let g_start = range.start + i;
                let g_end = g_start + 1;
                let x_start = i as f64 * 10.0;
                let x_end = (i + 1) as f64 * 10.0;
                carets.push((g_start, x_start));
                graphemes.push(GraphemeSpan {
                    start: g_start,
                    end: g_end,
                    x_start,
                    x_end,
                });
            }
            let width = slice.len() as f64 * 10.0;
            carets.push((range.end, width));
            Line {
                index,
                utf16: range.clone(),
                bytes: range.clone(),
                ascent: 15.0,
                descent: 5.0,
                leading: 0.0,
                height: 20.0,
                top,
                baseline_y: top + 15.0,
                width,
                width_trimmed: width,
                runs: Vec::new(),
                carets,
                graphemes,
                has_newline: slice.ends_with('\n'),
            }
        })
        .collect();
    Rc::new(Paragraph {
        lines,
        height: 40.0,
        width: 200.0,
        default_line_height: 20.0,
        fonts: Vec::new(),
        utf16_len: text.len(),
    })
}

#[test]
fn text_surface_drag_dead_zone_and_multi_click_granularity() {
    let body = "alpha beta gamma\nsecond line";
    let mut surface = TextSurface::new(body, true, false);
    surface.set_presentation(tekes_ui_controls::TextSurfacePresentation::Content);
    let para = make_two_line_paragraph(body);
    let frame = Rect::new(0.0, 0.0, 220.0, 60.0);
    surface.layout_with(frame, None, 1.0, 1.0, |_, _| para.clone());

    // 1. Single-click drag < 3.5pt maintains insertion point without creating accidental selection.
    let origin = Point::new(72.0, 10.0); // inside "beta" (6..10 -> 60..100pt)
    assert!(surface.pointer_down(origin, false, 1, 24.0).is_some());
    assert!(!surface.pointer_drag(Point::new(74.5, 10.0), 24.0));
    assert!(surface.input().selection().is_empty());
    surface.pointer_up();
    assert!(surface.input().selection().is_empty());

    // Dragging past 3.5pt threshold extends character selection normally.
    assert!(surface.pointer_down(origin, false, 1, 24.0).is_some());
    assert!(surface.pointer_drag(Point::new(92.0, 10.0), 24.0));
    assert!(!surface.input().selection().is_empty());
    surface.pointer_up();

    // 2. Double-click (click_count == 2) on "beta" and drag into "gamma" extends by whole words.
    assert!(
        surface
            .pointer_down(Point::new(75.0, 10.0), false, 2, 24.0)
            .is_some()
    );
    assert_eq!(surface.input().selection(), 6..10); // "beta"
    assert!(surface.pointer_drag(Point::new(125.0, 10.0), 24.0)); // middle of "gamma" (11..16)
    assert_eq!(surface.input().selection(), 6..16); // "beta gamma" (whole word boundary)
    // Dragging back left into "alpha" (0..5) keeps initial "beta" anchored.
    assert!(surface.pointer_drag(Point::new(15.0, 10.0), 24.0));
    assert_eq!(surface.input().selection(), 0..10); // "alpha beta"
    surface.pointer_up();

    // 3. Triple-click (click_count == 3) on paragraph 1 and drag into paragraph 2 extends by paragraph.
    assert!(
        surface
            .pointer_down(Point::new(75.0, 10.0), false, 3, 24.0)
            .is_some()
    );
    assert_eq!(surface.input().selection(), 0..17); // "alpha beta gamma\n"
    assert!(surface.pointer_drag(Point::new(25.0, 30.0), 24.0)); // inside "second"
    assert_eq!(surface.input().selection(), 0..body.len());
    surface.pointer_up();
}

// ---------------------------------------------------------------------------
// #483: SkeletonContent / ProgressContent delay + MenuContent shortcuts
// ---------------------------------------------------------------------------

#[test]
fn skeleton_and_progress_honor_show_delay_and_min_display_while_default_paints_immediately() {
    const ROOT: ComponentId = ComponentId(48301);
    const SKEL: ComponentId = ComponentId(48302);
    const PROG: ComponentId = ComponentId(48303);

    let bounds = Rect::new(0.0, 0.0, 240.0, 80.0);

    // Unconfigured defaults paint immediately even without motion_context.
    let mut immediate_host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![
                Content::new(SKEL, SkeletonContent::default()),
                Content::new(PROG, ProgressContent::new("Upload", 0.5)),
            ],
        ),
    ))
    .unwrap();
    let mut clockless = ClockText::clockless();
    let immediate_scene = render_host(&mut immediate_host, &mut clockless, bounds);
    assert!(!immediate_scene.is_empty());

    // Configured show_delay (100ms) + min_display (200ms).
    let mut delayed_host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![
                Content::new(
                    SKEL,
                    SkeletonContent::default()
                        .with_show_delay(Duration::from_millis(100))
                        .with_min_display(Duration::from_millis(200)),
                ),
                Content::new(
                    PROG,
                    ProgressContent::new("Sync", 0.4)
                        .with_show_delay(Duration::from_millis(100))
                        .with_min_display(Duration::from_millis(200)),
                ),
            ],
        ),
    ))
    .unwrap();
    let mut text = ClockText::clocked(0, false);

    let quad_count = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Quad(_) | Primitive::KeyedQuad { .. }))
            .count()
    };

    // Inside delay window (0ms, 60ms): neither draws quads (ContentNode still wraps empty clip).
    let s0 = render_host(&mut delayed_host, &mut text, bounds);
    assert_eq!(
        quad_count(&s0),
        0,
        "must not paint quads at t=0 during show_delay"
    );
    text.now = Duration::from_millis(60);
    let s60 = render_host(&mut delayed_host, &mut text, bounds);
    assert_eq!(
        quad_count(&s60),
        0,
        "must not paint quads at t=60ms during show_delay"
    );

    // Past show_delay (100ms): both draw normally.
    text.now = Duration::from_millis(100);
    let s100 = render_host(&mut delayed_host, &mut text, bounds);
    assert!(
        quad_count(&s100) > 0,
        "must paint once show_delay elapses at t=100ms"
    );

    // Mark inactive at t=150ms -> min_display (200ms from shown_at=100ms -> 300ms) keeps them visible.
    delayed_host
        .get_mut(SKEL)
        .unwrap()
        .component_mut::<SkeletonContent>()
        .unwrap()
        .set_active(false);
    delayed_host
        .get_mut(PROG)
        .unwrap()
        .component_mut::<ProgressContent>()
        .unwrap()
        .set_active(false);
    text.now = Duration::from_millis(200);
    let s200 = render_host(&mut delayed_host, &mut text, bounds);
    assert!(
        quad_count(&s200) > 0,
        "must stay visible until min_display elapses"
    );

    // Past min_display (300ms): both hide cleanly.
    text.now = Duration::from_millis(300);
    let s300 = render_host(&mut delayed_host, &mut text, bounds);
    assert_eq!(quad_count(&s300), 0, "must hide once min_display completes");

    // Fast completion before show_delay never flickers on screen.
    let mut fast_host = ContentHost::new(Content::new(
        ROOT,
        SkeletonContent::default()
            .with_show_delay(Duration::from_millis(100))
            .with_min_display(Duration::from_millis(200)),
    ))
    .unwrap();
    text.now = Duration::from_millis(0);
    assert_eq!(
        quad_count(&render_host(&mut fast_host, &mut text, bounds)),
        0
    );
    fast_host
        .get_mut(ROOT)
        .unwrap()
        .component_mut::<SkeletonContent>()
        .unwrap()
        .set_active(false);
    text.now = Duration::from_millis(150);
    assert_eq!(
        quad_count(&render_host(&mut fast_host, &mut text, bounds)),
        0
    );
}

#[test]
fn menu_content_renders_right_aligned_shortcut_hints() {
    const ROOT: ComponentId = ComponentId(48310);
    const MENU: ComponentId = ComponentId(48311);

    let mut menu = MenuContent::new("Commands", Vec::new());
    menu.set_entries(vec![
        MenuEntry::item("cmd", "Quick Open"),
        MenuEntry::item("save", "Save File"),
    ])
    .unwrap();
    menu = menu.with_shortcut("cmd", "⌘K").with_shortcut("save", "⌘S");

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(0.0, vec![Content::new(MENU, menu)]),
    ))
    .unwrap();
    let bounds = Rect::new(0.0, 0.0, 420.0, 300.0);
    let mut text = ClockText::clockless();
    render_host(&mut host, &mut text, bounds);

    assert!(
        host.accessibility_action(MENU, None, AccessibilityAction::Press)
            .consumed
    );
    text.drawn.clear();
    render_host(&mut host, &mut text, bounds);

    let cmd_label = text
        .drawn
        .iter()
        .find(|(s, _)| s == "Quick Open")
        .expect("drawn Quick Open label")
        .1;
    let cmd_shortcut = text
        .drawn
        .iter()
        .find(|(s, _)| s == "⌘K")
        .expect("drawn ⌘K shortcut")
        .1;
    let save_shortcut = text
        .drawn
        .iter()
        .find(|(s, _)| s == "⌘S")
        .expect("drawn ⌘S shortcut")
        .1;
    assert!(
        cmd_shortcut.min_x() > cmd_label.min_x(),
        "shortcut must render right of label: label={cmd_label:?}, shortcut={cmd_shortcut:?}"
    );
    assert!(
        (cmd_shortcut.max_x() - save_shortcut.max_x()).abs() < 0.5,
        "shortcuts must align flush to trailing menu edge"
    );
}
