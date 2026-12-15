use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, composition::*, layout::MeasuredChild,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};
#[derive(Debug)]
struct Screen {
    children: Vec<Content>,
    anchor: Rect,
    popup_clip: Option<Rect>,
    active: bool,
}
impl Component for Screen {
    fn active(&self) -> bool {
        self.active
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
        MeasuredChild::new(a)
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        for child in &mut self.children {
            let (f, c) = match child.id().0 {
                2 => (self.anchor, clip),
                6 => (
                    Rect::new(0., 64., frame.size.width, (frame.size.height - 64.).max(0.)),
                    clip,
                ),
                _ => (
                    frame,
                    self.popup_clip
                        .map(|c| c.intersection(&clip).unwrap_or_default())
                        .unwrap_or(clip),
                ),
            };
            child.arrange(text, f, c);
        }
    }
}
struct Text;
impl ButtonTextRenderer for Text {
    fn measure(&mut self, s: &str, _: proposal::TextRole, width: f32) -> Size {
        Size::new((s.len() as f32 * 7.).min(width), 18.)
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
fn popup(owner: u64, child: u64) -> Content {
    let mut popup = PopoverContent::new(
        "Original form",
        Content::new(ComponentId(child), Button::new("Save")),
    )
    .with_initial_focus(Some(ComponentId(child)));
    popup.set_dismiss_visible(false);
    Content::new(ComponentId(owner), popup)
}
fn fixture() -> ContentHost {
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        Screen {
            children: vec![
                popup(3, 4),
                Content::new(ComponentId(2), Button::new("Open form")),
                Content::new(ComponentId(6), Button::new("Background action")),
            ],
            anchor: Rect::new(20., 20., 120., 40.),
            popup_clip: None,
            active: true,
        },
    ))
    .unwrap();
    host.set_action_events(true);
    render(&mut host, 600., 500.);
    host
}
fn render(host: &mut ContentHost, w: f32, h: f32) -> Scene {
    let f = Rect::new(0., 0., w, h);
    let mut scene = Scene::new();
    host.render(&mut scene, &mut Text, f, f, Theme::LIGHT.into())
        .unwrap();
    scene
}
fn open(host: &mut ContentHost) -> PopoverSession {
    let session = host.show_popover(ComponentId(3), ComponentId(2)).unwrap();
    render(host, 600., 500.);
    session
}
fn state(host: &ContentHost) -> &PopoverContent {
    host.get(ComponentId(3))
        .unwrap()
        .component::<PopoverContent>()
        .unwrap()
}
fn closed(host: &mut ContentHost) -> Vec<PopoverClosed> {
    host.get_mut(ComponentId(3))
        .unwrap()
        .component_mut::<PopoverContent>()
        .unwrap()
        .take_closed()
}
#[test]
fn standard_entry_uses_original_anchor_and_subtree_above_later_background() {
    let mut h = fixture();
    let session = open(&mut h);
    assert_eq!(state(&h).layout().anchor, Rect::new(20., 20., 120., 40.));
    assert_eq!(h.focused(), Some(ComponentId(4)));
    let point = h.get(ComponentId(4)).unwrap().visible().unwrap().center();
    assert!(
        h.get(ComponentId(6))
            .unwrap()
            .visible()
            .unwrap()
            .contains(point)
    );
    h.event(&ContentEvent::PointerDown(point));
    h.event(&ContentEvent::PointerUp(point));
    assert_eq!(
        h.drain_actions()
            .iter()
            .map(|a| a.target)
            .collect::<Vec<_>>(),
        vec![ComponentId(4)]
    );
    assert!(
        !h.accessibility_action(ComponentId(6), None, AccessibilityAction::Press)
            .consumed
    );
    assert!(h.close_popover(session));
    assert_eq!(h.focused(), Some(ComponentId(2)));
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session,
            reason: PopoverCloseReason::Requested
        }]
    );
}
#[test]
fn stale_opening_and_replaced_owner_handles_cannot_close_current_form() {
    let mut h = fixture();
    let first = open(&mut h);
    assert!(h.close_popover(first));
    let second = open(&mut h);
    assert_ne!(first, second);
    assert!(!h.close_popover(first));
    assert!(state(&h).is_open());
    h.remove(ComponentId(3)).unwrap();
    h.insert(ComponentId(1), popup(3, 4)).unwrap();
    let third = open(&mut h);
    assert_ne!(second, third);
    assert!(!h.close_popover(second));
    assert!(state(&h).is_open());
}
#[test]
fn original_anchor_reorder_keeps_mount_and_resizes_use_sdk_clip() {
    let mut h = fixture();
    let session = open(&mut h);
    let mount = h.semantic_mount(ComponentId(4));
    h.reorder(
        ComponentId(1),
        &[ComponentId(6), ComponentId(3), ComponentId(2)],
    )
    .unwrap();
    for width in [180., 360., 720.] {
        render(&mut h, width, 300.);
        assert_eq!(state(&h).current_session(), Some(session));
        assert_eq!(h.semantic_mount(ComponentId(4)), mount);
        let f = state(&h).layout().frame;
        assert!(f.min_x() >= 0. && f.max_x() <= width && f.max_y() <= 300.);
    }
    h.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<Screen>()
        .unwrap()
        .popup_clip = Some(Rect::new(20., 70., 120., 180.));
    render(&mut h, 600., 500.);
    let l = state(&h).layout();
    assert!(
        l.frame.min_x() >= 20.
            && l.frame.max_x() <= 140.
            && l.frame.min_y() >= 70.
            && l.frame.max_y() <= 250.
    );
}
#[test]
fn original_anchor_hidden_unmounted_or_replaced_closes_without_return_to_replacement() {
    for reason in [
        PopoverCloseReason::AnchorHidden,
        PopoverCloseReason::AnchorUnmounted,
        PopoverCloseReason::AnchorReplaced,
    ] {
        let mut h = fixture();
        let session = open(&mut h);
        match reason {
            PopoverCloseReason::AnchorHidden => {
                h.get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<Screen>()
                    .unwrap()
                    .anchor = Rect::new(-800., 20., 120., 40.)
            }
            PopoverCloseReason::AnchorUnmounted => {
                h.remove(ComponentId(2)).unwrap();
            }
            _ => {
                let screen = h
                    .get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<Screen>()
                    .unwrap();
                let i = screen
                    .children
                    .iter()
                    .position(|c| c.id() == ComponentId(2))
                    .unwrap();
                screen.children[i] =
                    Content::new(ComponentId(2), Button::new("Replacement anchor"));
            }
        }
        render(&mut h, 600., 500.);
        assert!(!state(&h).is_open());
        assert_eq!(h.focused(), None);
        assert_eq!(closed(&mut h), vec![PopoverClosed { session, reason }]);
        assert!(!h.close_popover(session));
        assert!(!h.semantics().iter().any(|node| node.id == ComponentId(4)));
    }
}
#[test]
fn disabled_and_window_loss_retire_arms_and_never_reopen_on_activation() {
    let mut h = fixture();
    let session = open(&mut h);
    let point = h.get(ComponentId(4)).unwrap().visible().unwrap().center();
    h.event(&ContentEvent::PointerDown(point));
    h.set_window_active(false);
    assert!(!state(&h).is_open());
    assert_eq!(h.focused(), None);
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session,
            reason: PopoverCloseReason::WindowDeactivated
        }]
    );
    assert!(h.show_popover(ComponentId(3), ComponentId(2)).is_err());
    h.set_window_active(true);
    h.event(&ContentEvent::PointerUp(point));
    assert!(h.drain_actions().is_empty());
    assert!(!state(&h).is_open());
    let next = open(&mut h);
    h.get_mut(ComponentId(3))
        .unwrap()
        .component_mut::<PopoverContent>()
        .unwrap()
        .set_enabled(false);
    h.event(&ContentEvent::PointerMove(point));
    assert_eq!(h.focused(), None);
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session: next,
            reason: PopoverCloseReason::Disabled
        }]
    );
}
#[test]
fn second_original_popup_opens_above_earlier_popup_regardless_document_order() {
    let mut h = fixture();
    let first = open(&mut h);
    h.insert(ComponentId(1), popup(7, 8)).unwrap();
    h.reorder(
        ComponentId(1),
        &[
            ComponentId(7),
            ComponentId(3),
            ComponentId(2),
            ComponentId(6),
        ],
    )
    .unwrap();
    let nested = h.show_popover(ComponentId(7), ComponentId(4)).unwrap();
    render(&mut h, 600., 500.);
    assert_eq!(h.focused(), Some(ComponentId(8)));
    assert!(
        !h.accessibility_action(ComponentId(4), None, AccessibilityAction::Press)
            .consumed
    );
    assert!(h.close_popover(nested));
    assert_eq!(h.focused(), Some(ComponentId(4)));
    assert_eq!(state(&h).current_session(), Some(first));
}
#[test]
fn outside_and_escape_are_once_only_close_reasons_and_tab_is_scoped() {
    let mut h = fixture();
    let session = open(&mut h);
    for reverse in [false, true] {
        h.event(&ContentEvent::Key {
            key: ControlKey::Tab { reverse },
            down: true,
        });
        assert_eq!(h.focused(), Some(ComponentId(4)));
    }
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session,
            reason: PopoverCloseReason::Escape
        }]
    );
    let session = open(&mut h);
    let outside = Point::new(599., 499.);
    assert!(h.event(&ContentEvent::PointerDown(outside)).consumed);
    assert!(h.event(&ContentEvent::PointerUp(outside)).consumed);
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session,
            reason: PopoverCloseReason::OutsidePointer
        }]
    );
    assert!(h.drain_actions().is_empty());
}

#[test]
fn opening_standard_popover_does_not_cancel_an_existing_original_capture() {
    let mut h = fixture();
    let point = Point::new(300., 300.);
    assert!(h.event(&ContentEvent::PointerDown(point)).capture_pointer);
    let session = open(&mut h);
    h.event(&ContentEvent::PointerUp(point));
    assert_eq!(
        h.drain_actions()
            .iter()
            .map(|a| a.target)
            .collect::<Vec<_>>(),
        vec![ComponentId(6)]
    );
    assert_eq!(h.focused(), Some(ComponentId(4)));
    assert!(h.close_popover(session));
}
#[test]
fn closing_outer_owner_retires_nested_anchor_and_returns_to_original_invoker() {
    let mut h = fixture();
    let outer = open(&mut h);
    h.insert(ComponentId(1), popup(7, 8)).unwrap();
    let inner = h.show_popover(ComponentId(7), ComponentId(4)).unwrap();
    render(&mut h, 600., 500.);
    assert!(h.close_popover(outer));
    assert!(!h.close_popover(inner));
    assert_eq!(h.focused(), Some(ComponentId(2)));
    let events = h
        .get_mut(ComponentId(7))
        .unwrap()
        .component_mut::<PopoverContent>()
        .unwrap()
        .take_closed();
    assert_eq!(
        events,
        vec![PopoverClosed {
            session: inner,
            reason: PopoverCloseReason::AnchorHidden
        }]
    );
}
#[test]
fn clipped_owner_retires_original_input_and_ax_without_replaying_exit_on_return() {
    let mut h = fixture();
    let session = open(&mut h);
    h.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<Screen>()
        .unwrap()
        .popup_clip = Some(Rect::new(900., 900., 10., 10.));
    render(&mut h, 600., 500.);
    assert!(!state(&h).is_open());
    assert!(!state(&h).is_presented());
    assert_eq!(h.focused(), None);
    assert_eq!(
        closed(&mut h),
        vec![PopoverClosed {
            session,
            reason: PopoverCloseReason::OwnerHidden
        }]
    );
    h.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<Screen>()
        .unwrap()
        .popup_clip = None;
    render(&mut h, 600., 500.);
    assert!(!state(&h).is_open());
    assert!(!h.semantics().iter().any(|n| n.id == ComponentId(4)));
}

#[test]
fn inactive_host_rejects_late_background_input_and_ax_before_reactivation() {
    let mut h = fixture();
    open(&mut h);
    h.set_window_active(false);
    assert!(
        !h.accessibility_action(ComponentId(6), None, AccessibilityAction::Press)
            .consumed
    );
    assert!(!h.focus(Some(ComponentId(6)), true));
    h.event(&ContentEvent::PointerDown(Point::new(300., 300.)));
    h.event(&ContentEvent::PointerUp(Point::new(300., 300.)));
    h.event(&ContentEvent::Key {
        key: ControlKey::Tab { reverse: false },
        down: true,
    });
    assert!(h.drain_actions().is_empty());
    assert_eq!(h.focused(), None);
    h.set_window_active(true);
    assert!(!state(&h).is_open());
    assert!(
        h.accessibility_action(ComponentId(6), None, AccessibilityAction::Press)
            .activated
    );
}
#[test]
fn registered_shells_paint_once_in_opening_order_without_sibling_reordering() {
    let mut h = fixture();
    open(&mut h);
    h.insert(ComponentId(1), popup(7, 8)).unwrap();
    h.reorder(
        ComponentId(1),
        &[
            ComponentId(7),
            ComponentId(3),
            ComponentId(2),
            ComponentId(6),
        ],
    )
    .unwrap();
    h.show_popover(ComponentId(7), ComponentId(4)).unwrap();
    let scene = render(&mut h, 600., 500.);
    let frames = [
        state(&h).layout().frame,
        h.get(ComponentId(7))
            .unwrap()
            .component::<PopoverContent>()
            .unwrap()
            .layout()
            .frame,
    ];
    let color = tekes_ui_tokens::Palette::from(Theme::LIGHT)
        .color("surface-popover")
        .unwrap();
    let positions: Vec<_> = scene
        .primitives()
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match p {
            tekes_ui_scene::Primitive::Quad(q) if q.fill == color && frames.contains(&q.rect) => {
                Some((i, q.rect))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        positions.len(),
        2,
        "each original shell is painted exactly once"
    );
    assert_eq!(positions[0].1, frames[0]);
    assert_eq!(positions[1].1, frames[1]);
}

#[test]
fn opening_dialog_retires_external_popup_paint_and_keeps_dialog_popup_visible() {
    let mut h = fixture();
    h.insert(
        ComponentId(1),
        Content::new(
            ComponentId(20),
            DialogContent::new(
                "Modal",
                Content::new(ComponentId(21), TextContent::new("Header")),
                Content::new(ComponentId(22), Button::new("Dialog action")),
                popup(23, 24),
            ),
        ),
    )
    .unwrap();
    open(&mut h);
    h.show_dialog(ComponentId(20)).unwrap();
    let scene = render(&mut h, 600., 500.);
    assert!(!state(&h).is_open());
    let color = tekes_ui_tokens::Palette::from(Theme::LIGHT)
        .color("surface-popover")
        .unwrap();
    let count = |scene: &Scene, frame: Rect| {
        scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(p,
            tekes_ui_scene::Primitive::Quad(q) if q.fill == color && q.rect == frame)
            })
            .count()
    };
    assert_eq!(
        count(&scene, state(&h).layout().frame),
        0,
        "retiring background popup cannot cover modal"
    );
    assert!(!h.semantics().iter().any(|n| n.id == ComponentId(4)));
    h.show_popover(ComponentId(23), ComponentId(22)).unwrap();
    let scene = render(&mut h, 600., 500.);
    assert_eq!(
        count(
            &scene,
            h.get(ComponentId(23))
                .unwrap()
                .component::<PopoverContent>()
                .unwrap()
                .layout()
                .frame
        ),
        1,
        "original popup inside modal paints exactly once"
    );
    assert_eq!(h.focused(), Some(ComponentId(24)));
}

#[test]
fn projected_input_overlay_identity_is_original_mount_and_excludes_exit_paint() {
    let mut host = fixture();
    assert_eq!(host.input_overlay_owner(), None);
    let session = open(&mut host);
    assert_eq!(
        host.input_overlay_owner(),
        Some((ComponentId(3), host.semantic_mount(ComponentId(3)).unwrap()))
    );
    assert!(host.close_popover(session));
    assert_eq!(
        host.input_overlay_owner(),
        None,
        "retained closing paint is not an input scope"
    );
    render(&mut host, 600., 500.);
    let next = open(&mut host);
    host.cancel();
    assert_eq!(host.input_overlay_owner(), None);
    assert!(
        !host.close_popover(next),
        "old scope completion remained executable"
    );
}

#[test]
fn original_frame_demand_crosses_renderer_adapter_and_retires_after_motion() {
    struct Clock {
        now: std::time::Duration,
        reduced: bool,
        forwarded: bool,
    }
    impl ButtonTextRenderer for Clock {
        fn motion_context(&self) -> Option<tekes_ui_controls::ControlMotionContext> {
            Some(tekes_ui_controls::ControlMotionContext {
                now: self.now,
                reduced_motion: self.reduced,
            })
        }
        fn request_animation_frame(&mut self) {
            self.forwarded = true;
        }
        fn measure(&mut self, s: &str, role: proposal::TextRole, width: f32) -> Size {
            Text.measure(s, role, width)
        }
        fn draw(
            &mut self,
            scene: &mut Scene,
            s: &str,
            role: proposal::TextRole,
            frame: Rect,
            align: ButtonTextAlign,
            color: Rgba,
        ) {
            Text.draw(scene, s, role, frame, align, color);
        }
    }
    let mut host = fixture();
    let frame = Rect::new(0., 0., 600., 500.);
    let mut clock = Clock {
        now: std::time::Duration::ZERO,
        reduced: false,
        forwarded: false,
    };
    let session = host.show_popover(ComponentId(3), ComponentId(2)).unwrap();
    host.render(
        &mut Scene::new(),
        &mut clock,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
    assert!(clock.forwarded && host.animation_frame_requested());
    // Observing the demand does not acknowledge it or generate a new request.
    assert!(host.animation_frame_requested());
    clock.now = std::time::Duration::from_secs(2);
    clock.forwarded = false;
    host.render(
        &mut Scene::new(),
        &mut clock,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
    assert!(!host.animation_frame_requested() && !clock.forwarded);
    assert!(host.close_popover(session));
    host.render(
        &mut Scene::new(),
        &mut clock,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
    assert!(host.animation_frame_requested());
    clock.reduced = true;
    clock.forwarded = false;
    host.render(
        &mut Scene::new(),
        &mut clock,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
    assert!(!host.animation_frame_requested() && !clock.forwarded);
    host.set_window_active(false);
    assert!(!host.animation_frame_requested());
}

struct InlineEditorText;

impl ButtonTextRenderer for InlineEditorText {
    fn measure(&mut self, s: &str, role: proposal::TextRole, width: f32) -> Size {
        Text.measure(s, role, width)
    }
    fn draw(
        &mut self,
        scene: &mut Scene,
        s: &str,
        role: proposal::TextRole,
        frame: Rect,
        align: ButtonTextAlign,
        color: Rgba,
    ) {
        Text.draw(scene, s, role, frame, align, color);
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        Some(self)
    }
}

impl tekes_ui_controls::TextSurfaceTextRenderer for InlineEditorText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        _: &tekes_ui_text::model::Paragraph,
        _: Point,
        _: Rgba,
        _: Rect,
    ) {
    }
}

impl tekes_ui_controls::TextSurfaceHost for InlineEditorText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _: Option<f32>,
    ) -> std::rc::Rc<tekes_ui_text::model::Paragraph> {
        use tekes_ui_text::model::{Line, Paragraph};
        let line_height = role.style().line_height.max(18.0) as f64;
        let mut lines = Vec::new();
        let mut byte_offset = 0;
        let mut utf16_offset = 0;
        for (index, raw_line) in text.split('\n').enumerate() {
            let byte_len = raw_line.len();
            let utf16_len = raw_line.encode_utf16().count();
            let has_newline = byte_offset + byte_len < text.len();
            let extra_bytes = usize::from(has_newline);
            let extra_utf16 = usize::from(has_newline);
            let top = index as f64 * line_height;
            lines.push(Line {
                index,
                utf16: utf16_offset..(utf16_offset + utf16_len + extra_utf16),
                bytes: byte_offset..(byte_offset + byte_len + extra_bytes),
                ascent: line_height * 0.8,
                descent: line_height * 0.2,
                leading: 0.0,
                height: line_height,
                top,
                baseline_y: top + line_height * 0.8,
                width: 220.0,
                width_trimmed: 220.0,
                runs: Vec::new(),
                carets: vec![(utf16_offset, 0.0), (utf16_offset + utf16_len, 220.0)],
                graphemes: Vec::new(),
                has_newline,
            });
            byte_offset += byte_len + extra_bytes;
            utf16_offset += utf16_len + extra_utf16;
        }
        let height = (lines.len() as f64 * line_height).max(line_height);
        std::rc::Rc::new(Paragraph {
            lines,
            height,
            width: 220.0,
            default_line_height: line_height,
            fonts: Vec::new(),
            utf16_len: utf16_offset,
        })
    }
}

fn render_with_editor(host: &mut ContentHost, w: f32, h: f32) -> Scene {
    let f = Rect::new(0., 0., w, h);
    let mut scene = Scene::new();
    host.render(&mut scene, &mut InlineEditorText, f, f, Theme::LIGHT.into())
        .unwrap();
    scene
}

fn completion_list(id: ComponentId) -> Content {
    use tekes_ui_controls::extended::{
        KeyedListItem, KeyedListSnapshot, ListBudget, ListDatasetKey, ListItemKey,
    };
    let snap = KeyedListSnapshot {
        dataset: ListDatasetKey(7),
        items: vec![
            KeyedListItem {
                key: ListItemKey(1),
                name: "/heading".into(),
            },
            KeyedListItem {
                key: ListItemKey(2),
                name: "/callout".into(),
            },
            KeyedListItem {
                key: ListItemKey(3),
                name: "/code".into(),
            },
        ],
        display_items: vec![ListItemKey(1), ListItemKey(2), ListItemKey(3)],
    };
    let mut rows: Vec<ListRowDisplay> = snap
        .items
        .iter()
        .map(|item| ListRowDisplay {
            key: item.key,
            row_id: ComponentId(100 + item.key.0),
            display: ListDisplayUpdate::Keep,
        })
        .collect();
    let budget = ListBudget {
        max_items: 32,
        max_display_items: 32,
        max_utf8_bytes: 16_384,
        max_staging_units: 4_096,
    };
    let mut list =
        SelectableListContent::keyed("Slash commands", &snap, &mut rows, budget).unwrap();
    let _ = list.select_key(ListItemKey(1));
    Content::new(id, list)
}

#[test]
fn non_modal_popover_renders_floating_surface_and_preserves_editor_focus_and_ime() {
    use tekes_ui_controls::extended::ListItemKey;
    use tekes_ui_scene::Primitive;

    const ROOT: ComponentId = ComponentId(1);
    const EDITOR: ComponentId = ComponentId(2);
    const POPUP: ComponentId = ComponentId(3);
    const LIST: ComponentId = ComponentId(4);
    const BG: ComponentId = ComponentId(6);

    let mut host = ContentHost::new(Content::new(
        ROOT,
        Screen {
            children: vec![
                Content::new(
                    POPUP,
                    PopoverContent::non_modal("Slash Commands", completion_list(LIST))
                        .with_max_content_width(Some(240.0)),
                ),
                Content::new(EDITOR, TextFieldContent::new("Draft", "")),
                Content::new(BG, Button::new("Background action")),
            ],
            anchor: Rect::new(20., 20., 240., 40.),
            popup_clip: None,
            active: true,
        },
    ))
    .unwrap();
    host.set_action_events(true);
    render_with_editor(&mut host, 600., 500.);

    // Focus inline editor and start an active Chinese IME preedit composition.
    assert!(host.focus(Some(EDITOR), false));
    let epoch_before = host.focus_epoch();
    host.event(&ContentEvent::Preedit {
        text: "nihao".into(),
        selection: 5..5,
        replacement: None,
        clauses: vec![],
    });
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focused_text().unwrap().input().text(), "nihao");
    assert_eq!(host.focused_text().unwrap().input().marked(), Some(0..5));

    // Opening the non-modal floating popover must NOT steal focus or clear IME preedit.
    let session = host.show_popover(POPUP, EDITOR).unwrap();
    let scene = render_with_editor(&mut host, 600., 500.);
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);
    assert_eq!(host.focused_text().unwrap().input().text(), "nihao");
    assert_eq!(host.focused_text().unwrap().input().marked(), Some(0..5));

    // Verify SurfaceKind::Floating elevation shadows, floating radius, and hairline border.
    let popup_frame = state(&host).layout().frame;
    assert!(!popup_frame.is_empty());
    let floating_radius = proposal::metric("radius", "radius-floating").unwrap();
    assert!(
        scene
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::Shadow(_))),
        "non-modal popover must paint Floating elevation shadows"
    );
    assert!(
        scene.primitives().iter().any(|p| matches!(
            p,
            Primitive::Quad(q)
                if (q.rect.min_x() - popup_frame.min_x()).abs() < 0.5
                    && (q.rect.min_y() - popup_frame.min_y()).abs() < 0.5
                    && (q.corner_radii.top_left - floating_radius).abs() < 0.5
                    && q.border_width > 0.0
        )),
        "non-modal popover must paint floating radius and hairline border"
    );

    // While IME composition is active, navigation/Escape keys belong to the composing editor.
    host.event(&ContentEvent::Key {
        key: ControlKey::Down,
        down: true,
    });
    host.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert!(state(&host).is_open());
    assert_eq!(
        host.get(LIST)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(1))
    );
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);

    // Commit IME text into the editor while the floating popover remains open.
    host.event(&ContentEvent::Commit {
        text: "你好".into(),
        replacement: None,
    });
    assert_eq!(host.focused_text().unwrap().input().text(), "你好");
    assert_eq!(host.focused_text().unwrap().input().marked(), None);
    assert!(state(&host).is_open());
    assert_eq!(host.focused(), Some(EDITOR));

    // When not composing, Down / TextCommand::MoveDown / MoveUp / Enter navigate the
    // floating list while keeping focus and focus_epoch exclusively on the editor.
    host.drain_actions();
    host.event(&ContentEvent::Key {
        key: ControlKey::Down,
        down: true,
    });
    assert_eq!(
        host.get(LIST)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(2))
    );
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);

    host.event(&ContentEvent::TextCommand(TextEditCommand::MoveDown));
    assert_eq!(
        host.get(LIST)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(3))
    );
    host.event(&ContentEvent::TextCommand(TextEditCommand::MoveUp));
    assert_eq!(
        host.get(LIST)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(2))
    );
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);

    // Accessibility tree must report ONLY the inline editor as focused.
    let focused_ax: Vec<_> = host
        .semantics()
        .into_iter()
        .filter(|node| node.focused)
        .map(|node| node.id)
        .collect();
    assert_eq!(focused_ax, vec![EDITOR]);

    // Enter activates the selected candidate without stealing focus.
    host.drain_action_records();
    host.event(&ContentEvent::Key {
        key: ControlKey::Enter,
        down: true,
    });
    let actions = host.drain_action_records();
    assert!(actions.iter().any(|a| {
        a.action.target == LIST
            && matches!(
                a.payload,
                Some(ContentActionPayload::ListIntent(ref intent))
                    if intent.kind == ListIntentKind::Activated
                        && intent.key == ListItemKey(2)
            )
    }));
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);

    // Typing and starting a fresh IME composition continue seamlessly while open.
    host.event(&ContentEvent::Commit {
        text: "/".into(),
        replacement: None,
    });
    assert_eq!(host.focused_text().unwrap().input().text(), "你好/");
    host.event(&ContentEvent::Preedit {
        text: "zhong".into(),
        selection: 5..5,
        replacement: None,
        clauses: vec![],
    });
    assert_eq!(host.focused_text().unwrap().input().text(), "你好/zhong");
    assert!(host.focused_text().unwrap().input().marked().is_some());

    // Clicking a candidate row inside the floating popover (above background BG)
    // selects/activates it without stealing focus or clearing IME preedit.
    render_with_editor(&mut host, 600., 500.);
    let row3_point = host
        .semantics()
        .into_iter()
        .find(|n| n.id == LIST)
        .unwrap()
        .parts[2]
        .frame
        .center();
    assert!(
        host.get(BG)
            .unwrap()
            .visible()
            .unwrap()
            .contains(row3_point),
        "test setup expects popup row to overlap background sibling"
    );
    host.drain_actions();
    host.event(&ContentEvent::PointerDown(row3_point));
    host.event(&ContentEvent::PointerUp(row3_point));
    let click_actions = host.drain_actions();
    assert!(click_actions.iter().all(|a| a.target != BG));
    assert!(click_actions.iter().any(|a| a.target == LIST));
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);
    assert!(host.focused_text().unwrap().input().marked().is_some());

    // Closing programmatically preserves focus, focus_epoch, and IME preedit.
    assert!(host.close_popover(session));
    assert!(!state(&host).is_open());
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);
    assert!(host.focused_text().unwrap().input().marked().is_some());

    // Re-open, clear preedit, and verify Escape dismissal preserves editor focus.
    host.event(&ContentEvent::Unmark);
    let esc_session = host.show_popover(POPUP, EDITOR).unwrap();
    render_with_editor(&mut host, 600., 500.);
    host.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert!(!state(&host).is_open());
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);
    assert!(closed(&mut host).contains(&PopoverClosed {
        session: esc_session,
        reason: PopoverCloseReason::Escape,
    }));

    // Re-open: clicking inside the anchor editor keeps the popover open;
    // clicking outside dismisses with OutsidePointer while keeping editor focused.
    let outside_session = host.show_popover(POPUP, EDITOR).unwrap();
    render_with_editor(&mut host, 600., 500.);
    let anchor_center = state(&host).layout().anchor.center();
    host.event(&ContentEvent::PointerDown(anchor_center));
    host.event(&ContentEvent::PointerUp(anchor_center));
    assert!(state(&host).is_open());

    let outside_point = Point::new(550., 450.);
    host.event(&ContentEvent::PointerDown(outside_point));
    host.event(&ContentEvent::PointerUp(outside_point));
    assert!(!state(&host).is_open());
    assert_eq!(host.focused(), Some(EDITOR));
    assert!(closed(&mut host).contains(&PopoverClosed {
        session: outside_session,
        reason: PopoverCloseReason::OutsidePointer,
    }));
}

#[test]
fn floating_surface_renders_floating_elevation_clamps_to_viewport_and_never_steals_focus() {
    use tekes_ui_scene::Primitive;

    #[derive(Debug)]
    struct FloatingHostScreen {
        children: Vec<Content>,
    }
    impl Component for FloatingHostScreen {
        fn children(&self) -> &[Content] {
            &self.children
        }
        fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
            Some(&mut self.children)
        }
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
            MeasuredChild::new(a)
        }
        fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
            for child in &mut self.children {
                let f = match child.id().0 {
                    2 => Rect::new(20., 120., 240., 40.),
                    // Flush against the top-left viewport edge to test viewport_margin clamping.
                    3 => Rect::new(0., 0., 200., 52.),
                    _ => frame,
                };
                child.arrange(text, f, clip);
            }
        }
    }

    const ROOT: ComponentId = ComponentId(1);
    const EDITOR: ComponentId = ComponentId(2);
    const SURFACE: ComponentId = ComponentId(3);
    const ACTION: ComponentId = ComponentId(4);

    let surface = FloatingSurface::new(Content::new(ACTION, Button::new("Insert heading")))
        .with_viewport_margin(6.0);
    let mut host = ContentHost::new(Content::new(
        ROOT,
        FloatingHostScreen {
            children: vec![
                Content::new(EDITOR, TextFieldContent::new("Draft", "")),
                Content::new(SURFACE, surface),
            ],
        },
    ))
    .unwrap();
    host.set_action_events(true);
    let scene = render_with_editor(&mut host, 600., 500.);

    // Viewport-safe clamping keeps the floating card inset by viewport_margin.
    let arranged = host
        .get(SURFACE)
        .unwrap()
        .component::<FloatingSurface>()
        .unwrap()
        .arranged_frame();
    assert!(arranged.min_x() >= 6.0 && arranged.min_y() >= 6.0);

    // Renders SurfaceKind::Floating elevation shadows, floating radius, and hairline border.
    let floating_radius = proposal::metric("radius", "radius-floating").unwrap();
    assert!(
        scene
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::Shadow(_))),
        "FloatingSurface must emit elevation shadow primitives"
    );
    assert!(
        scene.primitives().iter().any(|p| matches!(
            p,
            Primitive::Quad(q)
                if (q.rect.min_x() - arranged.min_x()).abs() < 0.5
                    && (q.rect.min_y() - arranged.min_y()).abs() < 0.5
                    && (q.corner_radii.top_left - floating_radius).abs() < 0.5
                    && q.border_width > 0.0
        )),
        "FloatingSurface must emit floating radius and hairline border"
    );

    // Focus the inline editor and start an IME preedit composition.
    assert!(host.focus(Some(EDITOR), false));
    let epoch_before = host.focus_epoch();
    host.event(&ContentEvent::Preedit {
        text: "biaoti".into(),
        selection: 6..6,
        replacement: None,
        clauses: vec![],
    });

    // Clicking the button inside FloatingSurface activates it without stealing focus or IME.
    let button_point = host.get(ACTION).unwrap().visible().unwrap().center();
    host.event(&ContentEvent::PointerDown(button_point));
    host.event(&ContentEvent::PointerUp(button_point));
    let actions = host.drain_actions();
    assert!(actions.iter().any(|a| a.target == ACTION));
    assert_eq!(host.focused(), Some(EDITOR));
    assert_eq!(host.focus_epoch(), epoch_before);
    assert_eq!(host.focused_text().unwrap().input().text(), "biaoti");
    assert_eq!(host.focused_text().unwrap().input().marked(), Some(0..6));

    // Tab traversal must skip FloatingSurface and keep focus on the editor.
    host.event(&ContentEvent::Unmark);
    host.event(&ContentEvent::Key {
        key: ControlKey::Tab { reverse: false },
        down: true,
    });
    assert_eq!(host.focused(), Some(EDITOR));
}
