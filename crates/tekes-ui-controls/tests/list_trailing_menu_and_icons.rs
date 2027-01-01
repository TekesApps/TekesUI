use std::cell::RefCell;
use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey,
    composition::{
        AccessibilityAction, Component, ComponentId, Content, ContentActionPayload, ContentEvent,
        ContentHost, ContentRole, IconImage, KeyedSelectableListContent, ListDisplayUpdate,
        ListRowDisplay, ListTrailingAction, MenuContent, MenuEntry, PointerButton, PointerEvent,
        PointerModifiers, PointerPhase, SelectableListContent, StackContent, TextContent,
    },
    extended::{KeyedListSnapshot, ListBudget, ListDatasetKey, ListItemKey},
    layout::Insets,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Point, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};

#[derive(Default)]
struct RecordingIcons {
    drawn: Rc<RefCell<Vec<(String, f32)>>>,
}

impl IconRenderer for RecordingIcons {
    fn draw_icon(&mut self, _scene: &mut Scene, name: &str, frame: Rect, _tint: Rgba) {
        self.drawn
            .borrow_mut()
            .push((name.to_owned(), frame.size.width));
    }
    fn prepare_icon(
        &mut self,
        name: &str,
        size: f32,
        _scale: f32,
        _tint: Rgba,
    ) -> Result<IconImage, tekes_ui_controls::composition::IconRenderError> {
        let mut drawn = self.drawn.borrow_mut();
        let next = (drawn.len() as u32) + 1;
        drawn.push((name.to_owned(), size));
        Ok(IconImage::new(ImageId(next), Rc::new(())))
    }
}

struct StubText {
    icons: RecordingIcons,
    now_ms: Option<u64>,
    requested: bool,
}

impl StubText {
    fn new(drawn: Rc<RefCell<Vec<(String, f32)>>>) -> Self {
        Self {
            icons: RecordingIcons { drawn },
            now_ms: None,
            requested: false,
        }
    }
}

impl ButtonTextRenderer for StubText {
    fn motion_context(&self) -> Option<tekes_ui_controls::ControlMotionContext> {
        self.now_ms
            .map(|ms| tekes_ui_controls::ControlMotionContext {
                now: std::time::Duration::from_millis(ms),
                reduced_motion: false,
            })
    }
    fn request_animation_frame(&mut self) {
        self.requested = true;
    }
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        Size::new(
            (value.chars().count() as f32 * 7.0).min(width.max(0.0)),
            role.style().line_height,
        )
    }
    fn draw(
        &mut self,
        _scene: &mut Scene,
        _text: &str,
        _role: proposal::TextRole,
        _frame: Rect,
        _align: ButtonTextAlign,
        _ink: Rgba,
    ) {
    }
}

fn pointer_event(position: Point, phase: PointerPhase, button: PointerButton) -> ContentEvent {
    ContentEvent::Pointer(PointerEvent {
        position,
        phase,
        button: Some(button),
        modifiers: PointerModifiers::default(),
        click_count: 1,
    })
}

fn render_host(host: &mut ContentHost, drawn: &Rc<RefCell<Vec<(String, f32)>>>) -> Scene {
    drawn.borrow_mut().clear();
    let mut scene = Scene::new();
    let mut text = StubText::new(Rc::clone(drawn));
    let frame = Rect::new(0.0, 0.0, 240.0, 200.0);
    host.render(&mut scene, &mut text, frame, frame, Theme::LIGHT.into())
        .expect("render host");
    scene
}

fn build_fixture(
    right_offset: f32,
) -> (
    ContentHost,
    ComponentId,
    ComponentId,
    ComponentId,
    ComponentId,
    ComponentId,
) {
    const ROOT: ComponentId = ComponentId(1);
    const LIST: ComponentId = ComponentId(2);
    const ROW_A: ComponentId = ComponentId(10);
    const ROW_B: ComponentId = ComponentId(11);
    const MENU_A: ComponentId = ComponentId(20);
    const MENU_B: ComponentId = ComponentId(21);

    let snap = KeyedListSnapshot {
        dataset: ListDatasetKey(1),
        items: vec![
            tekes_ui_controls::extended::KeyedListItem {
                key: ListItemKey(1),
                name: "Row A".into(),
            },
            tekes_ui_controls::extended::KeyedListItem {
                key: ListItemKey(2),
                name: "Row B".into(),
            },
        ],
        display_items: vec![ListItemKey(1), ListItemKey(2)],
    };
    let mut rows = vec![
        ListRowDisplay {
            key: ListItemKey(1),
            row_id: ROW_A,
            display: ListDisplayUpdate::Replace(Content::new(
                ComponentId(100),
                TextContent::new("Row A"),
            )),
        },
        ListRowDisplay {
            key: ListItemKey(2),
            row_id: ROW_B,
            display: ListDisplayUpdate::Replace(Content::new(
                ComponentId(101),
                TextContent::new("Row B"),
            )),
        },
    ];
    let budget = ListBudget {
        max_items: 32,
        max_display_items: 32,
        max_utf8_bytes: 4096,
        max_staging_units: 1024,
    };
    let mut list = SelectableListContent::keyed("Sessions", &snap, &mut rows, budget)
        .expect("build keyed list");
    list.set_navigation_layout(true);
    list.set_trailing_context_action(Some(
        ListTrailingAction::new("tekes-more", "Thread actions").with_right_offset(right_offset),
    ));

    let entries = vec![
        MenuEntry::item("pin", "Pin"),
        MenuEntry::item("copy_id", "Copy session ID"),
        MenuEntry::Separator,
        MenuEntry::item("archive", "Archive"),
    ];
    let menu_a = MenuContent::context_menu("Row A actions", entries.clone())
        .unwrap()
        .with_icon("pin", "tekes-pin")
        .with_icon("copy_id", "tekes-copy")
        .with_icon("archive", "tekes-archive");
    let menu_b = MenuContent::context_menu("Row B actions", entries)
        .unwrap()
        .with_icon("pin", "tekes-pin")
        .with_icon("copy_id", "tekes-copy")
        .with_icon("archive", "tekes-archive");

    let root = StackContent::vertical(
        0.0,
        vec![
            Content::new(LIST, list),
            Content::new(MENU_A, menu_a),
            Content::new(MENU_B, menu_b),
        ],
    )
    .into_content_with_padding(ROOT, Insets::ZERO);

    let mut host = ContentHost::with_actions(root).expect("host");
    host.set_window_active(true);
    host.bind_context_menu(ROW_A, MENU_A).expect("bind A");
    host.bind_context_menu(ROW_B, MENU_B).expect("bind B");
    (host, LIST, ROW_A, ROW_B, MENU_A, MENU_B)
}

#[test]
fn trailing_button_and_right_click_share_menu_without_stealing_selection() {
    assert_eq!(
        ListTrailingAction::new("tekes-more", "Thread actions").content_clearance(),
        24.0
    );
    assert_eq!(
        ListTrailingAction::new("tekes-more", "Thread actions")
            .with_right_offset(26.0)
            .content_clearance(),
        50.0
    );
    let (mut host, list_id, row_a, row_b, menu_a, menu_b) = build_fixture(0.0);
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let _ = host.set_keyed_list_selection(list_id, Some(ListItemKey(1)));
    let _ = render_host(&mut host, &drawn);

    // Selected row A shows `tekes-more`.
    assert!(
        drawn.borrow().iter().any(|(name, _)| name == "tekes-more"),
        "expected trailing tekes-more icon on selected row, got {:?}",
        drawn.borrow()
    );

    let btn_b = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .trailing_action_rect_for_row(row_b)
        .expect("trailing rect for row B");
    assert!(btn_b.size.width >= 16.0 && btn_b.size.height >= 16.0);

    // Click trailing `…` on UNSELECTED row B -> opens MENU_B anchored to `…`, does NOT change selection.
    let resp = host.event(&pointer_event(
        btn_b.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    assert!(resp.consumed);
    let _ = host.event(&pointer_event(
        btn_b.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    let _ = render_host(&mut host, &drawn);

    assert!(
        host.get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open(),
        "clicking trailing `…` must open row B menu"
    );
    assert!(
        !host
            .get(menu_a)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(
        host.get(list_id)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(1)),
        "clicking `…` must NOT steal selection from row A"
    );
    assert!(
        host.drain_action_records()
            .iter()
            .all(|r| !matches!(r.payload, Some(ContentActionPayload::ListIntent(_)))),
        "clicking `…` must NOT emit ListIntent"
    );
    // Leading SVG icons on menu items must render.
    let icon_names: Vec<String> = drawn.borrow().iter().map(|(n, _)| n.clone()).collect();
    assert!(
        icon_names.iter().any(|n| n == "tekes-pin"),
        "expected tekes-pin icon in open menu, got {icon_names:?}"
    );
    assert!(
        icon_names.iter().any(|n| n == "tekes-copy"),
        "expected tekes-copy icon in open menu, got {icon_names:?}"
    );
    assert!(
        icon_names.iter().any(|n| n == "tekes-archive"),
        "expected tekes-archive icon in open menu, got {icon_names:?}"
    );

    // Programmatic selection change while MENU_B is open must NOT retarget MENU_B.
    let _ = host.set_keyed_list_selection(list_id, Some(ListItemKey(2)));
    let _ = render_host(&mut host, &drawn);
    assert!(
        host.get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );

    // Pressing `…` on row B again toggles MENU_B closed.
    let _ = host.event(&pointer_event(
        btn_b.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = render_host(&mut host, &drawn);
    assert!(
        !host
            .get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open(),
        "clicking `…` again must close open menu"
    );

    // Right-click on row A opens MENU_A without changing selection (still row B).
    let row_a_center = host.get(row_a).unwrap().frame().center();
    let _ = host.event(&pointer_event(
        row_a_center,
        PointerPhase::Down,
        PointerButton::Secondary,
    ));
    let _ = render_host(&mut host, &drawn);
    assert!(
        host.get(menu_a)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(
        host.get(list_id)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(2))
    );

    // Escape closes the open context menu.
    let _ = host.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    let _ = render_host(&mut host, &drawn);
    assert!(
        !host
            .get(menu_a)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );

    // Accessibility Press on trailing `…` part opens row B menu.
    let trailing_part = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .semantic_parts()
        .into_iter()
        .find(|p| p.semantics.role == ContentRole::Button && p.semantics.name.contains("Row B"))
        .expect("accessible trailing button part for Row B");
    let ax_resp = host.accessibility_action(
        list_id,
        Some(trailing_part.index),
        AccessibilityAction::Press,
    );
    assert!(ax_resp.consumed);
    let _ = render_host(&mut host, &drawn);
    assert!(
        host.get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open(),
        "AX Press on trailing `…` part must open Row B menu"
    );
}

#[test]
fn trailing_action_right_offset_keeps_content_right_edge_unshifted() {
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let (mut host0, list0, _, row_b0, _, _) = build_fixture(0.0);
    let _ = render_host(&mut host0, &drawn);
    let rect0 = host0
        .get(list0)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .trailing_action_rect_for_row(row_b0)
        .expect("rect0");
    let content0 = host0.get(ComponentId(101)).unwrap().frame();

    let (mut host22, list22, _, row_b22, _, _) = build_fixture(22.0);
    let _ = render_host(&mut host22, &drawn);
    let rect22 = host22
        .get(list22)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .trailing_action_rect_for_row(row_b22)
        .expect("rect22");
    let content22 = host22.get(ComponentId(101)).unwrap().frame();

    assert!(
        (rect0.min_x() - rect22.min_x() - 22.0).abs() < 0.01,
        "right_offset=22 must shift trailing trigger left by 22pt: r0={rect0:?} r22={rect22:?}"
    );
    assert!(
        content22.max_x() > content0.max_x() + 20.0,
        "right_offset>0 must NOT shrink row content width: c0={content0:?} c22={content22:?}"
    );
}

#[test]
fn open_context_menu_blocks_occluded_list_trailing_action_hit() {
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let (mut host, list_id, _row_a, row_b, menu_a, menu_b) = build_fixture(26.0);
    let _ = render_host(&mut host, &drawn);

    // Measure row B's trailing `…` button so we can place MENU_A's popup directly over it.
    let btn_b = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .trailing_action_rect_for_row(row_b)
        .expect("trailing rect for row B");

    // Open MENU_A anchored directly above row B's trailing `…` so an item overlaps btn_b.
    let binding_a = host
        .context_menu_binding(ComponentId(10))
        .expect("binding A");
    let _ = host
        .request_context_menu_anchored(
            binding_a,
            Rect::new(btn_b.min_x() - 10.0, 0.0, 24.0, 20.0),
            tekes_ui_controls::composition::ContentActionSource::Pointer,
        )
        .expect("open menu A");
    let _ = render_host(&mut host, &drawn);

    let item_part = host
        .get(menu_a)
        .unwrap()
        .component::<MenuContent>()
        .unwrap()
        .semantic_parts()
        .into_iter()
        .find(|p| !p.semantics.name.is_empty() && p.frame.intersection(&btn_b).is_some())
        .expect("menu A item overlapping row B trailing action");
    let overlap_point = item_part
        .frame
        .intersection(&btn_b)
        .expect("overlap intersection")
        .center();
    let expected_name = item_part.semantics.name.clone();

    let _ = host.drain_action_records();
    let _ = host.event(&pointer_event(
        overlap_point,
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        overlap_point,
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    let records = host.drain_action_records();
    let _ = render_host(&mut host, &drawn);

    assert!(
        records.iter().any(|r| {
            r.action.target == menu_a
                && matches!(
                    &r.payload,
                    Some(ContentActionPayload::MenuSelection(sel))
                        if sel.label() == expected_name
                )
        }),
        "clicking overlapped menu item `{expected_name}` must emit MenuSelection for menu_a, got {records:?}"
    );
    assert!(
        !host
            .get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open(),
        "occluded row B context menu must NOT open when clicking inside open menu_a"
    );
}

#[test]
fn navigation_trailing_pair_axes_aux_click_drag_cancel_visibility_and_ax() {
    use std::collections::BTreeMap;
    use tekes_ui_controls::composition::{AccessibilityAction, ContentRole, ListRowAction};

    let (mut host, list_id, row_a, row_b, menu_a, menu_b) = build_fixture(0.0);
    let mut actions = BTreeMap::new();
    actions.insert(
        ListItemKey(1),
        ListRowAction::new("direct", "tekes-pinned", "Unpin").with_always_visible(true),
    );
    actions.insert(
        ListItemKey(2),
        ListRowAction::new("direct", "tekes-pin", "Pin").with_always_visible(false),
    );
    host.get_mut(list_id)
        .unwrap()
        .component_mut::<KeyedSelectableListContent>()
        .unwrap()
        .set_row_auxiliary_actions(actions);
    let _ = host.set_keyed_list_selection(list_id, Some(ListItemKey(1)));

    let drawn = Rc::new(RefCell::new(Vec::new()));
    let _ = render_host(&mut host, &drawn);

    // At rest: row A (selected) shows both aux + more; check axes on 240pt viewport.
    let list_frame = host.get(list_id).unwrap().frame();
    let list = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap();
    let row_a_aux = list
        .auxiliary_action_rect_for_row(row_a)
        .expect("row A aux");
    let row_a_more = list
        .trailing_action_rect_for_row(row_a)
        .expect("row A more");
    let row_b_aux = list
        .auxiliary_action_rect_for_row(row_b)
        .expect("row B aux");
    let row_b_more = list
        .trailing_action_rect_for_row(row_b)
        .expect("row B more");
    assert!(
        (row_a_more.center().x - (list_frame.max_x() - 14.0)).abs() < 0.01,
        "primary … must align flush to right compact slot center"
    );
    assert!(
        (row_a_aux.center().x - (list_frame.max_x() - 42.0)).abs() < 0.01,
        "auxiliary button must align one compact slot left of primary"
    );
    assert!(row_a_aux.max_x() < row_a_more.min_x());

    // Content box right edge must stop left of auxiliary button with gap >= 3.5pt.
    let row_a_content = host.get(ComponentId(100)).unwrap().frame();
    assert!(
        row_a_aux.min_x() - row_a_content.max_x() >= 3.5,
        "content must clear auxiliary slot: content_max_x={} aux_min_x={}",
        row_a_content.max_x(),
        row_a_aux.min_x()
    );

    // Unselected row B at rest hides unpinned icon (only selected row A draws tekes-pinned + tekes-more).
    assert!(drawn.borrow().iter().any(|(n, _)| n == "tekes-pinned"));
    assert!(!drawn.borrow().iter().any(|(n, _)| n == "tekes-pin"));

    // Hovering unselected row B reveals its tekes-pin and tekes-more.
    let _ = host.event(&pointer_event(
        row_b_aux.center(),
        PointerPhase::Move,
        PointerButton::Primary,
    ));
    let _ = render_host(&mut host, &drawn);
    assert!(drawn.borrow().iter().any(|(n, _)| n == "tekes-pin"));
    assert_eq!(
        drawn
            .borrow()
            .iter()
            .filter(|(n, _)| n == "tekes-more")
            .count(),
        2
    );

    // Clicking aux on unselected row B emits ListRowAction without changing selection or opening menu.
    let _ = host.drain_action_records();
    let _ = host.event(&pointer_event(
        row_b_aux.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        row_b_aux.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    let records = host.drain_action_records();
    assert!(records.iter().any(|r| {
        r.action.target == list_id
            && matches!(
                &r.payload,
                Some(ContentActionPayload::ListRowAction(i))
                    if i.key == ListItemKey(2) && i.action_id == "direct"
            )
    }));
    assert!(
        records
            .iter()
            .all(|r| !matches!(r.payload, Some(ContentActionPayload::ListIntent(_))))
    );
    assert_eq!(
        host.get(list_id)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(1)),
        "clicking auxiliary action must not steal selection"
    );
    assert!(
        !host
            .get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );

    // Dragging off auxiliary button before PointerUp cancels cleanly (no ghost click).
    let _ = host.event(&pointer_event(
        row_b_aux.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        row_a_aux.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    assert!(host.drain_action_records().is_empty());

    // Clicking primary `…` on row B opens MENU_B without changing selection or emitting ListRowAction.
    let _ = host.event(&pointer_event(
        row_b_more.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        row_b_more.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    let _ = render_host(&mut host, &drawn);
    assert!(
        host.get(menu_b)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );
    assert!(
        !host
            .get(menu_a)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(
        host.get(list_id)
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
            .selected_key(),
        Some(ListItemKey(1))
    );
    // Close MENU_B before AX press check.
    let _ = host.event(&pointer_event(
        Point::new(0.0, 0.0),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        Point::new(0.0, 0.0),
        PointerPhase::Up,
        PointerButton::Primary,
    ));

    // AX Press on row B's published auxiliary SemanticPart dispatches ListRowAction cleanly.
    let aux_part = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap()
        .semantic_parts()
        .into_iter()
        .find(|p| p.semantics.role == ContentRole::Button && p.semantics.name == "Pin: Row B")
        .expect("published Pin: Row B button part");
    let _ = host.drain_action_records();
    let ax_resp =
        host.accessibility_action(list_id, Some(aux_part.index), AccessibilityAction::Press);
    assert!(ax_resp.consumed);
    let ax_records = host.drain_action_records();
    assert!(ax_records.iter().any(|r| {
        r.action.target == list_id
            && matches!(
                &r.payload,
                Some(ContentActionPayload::ListRowAction(i))
                    if i.key == ListItemKey(2) && i.action_id == "direct"
            )
    }));

    // always_visible = true on unselected row A still renders when selection moves to row B.
    let _ = host.set_keyed_list_selection(list_id, Some(ListItemKey(2)));
    let _ = host.event(&pointer_event(
        Point::new(0.0, 0.0),
        PointerPhase::Move,
        PointerButton::Primary,
    ));
    let _ = render_host(&mut host, &drawn);
    assert!(
        drawn.borrow().iter().any(|(n, _)| n == "tekes-pinned"),
        "always_visible aux action must stay painted even when row is unselected and unhovered"
    );

    // Disabled auxiliary action ignores pointer & AX press.
    let mut disabled_actions = BTreeMap::new();
    disabled_actions.insert(
        ListItemKey(1),
        ListRowAction::new("direct", "tekes-pinned", "Unpin")
            .with_always_visible(true)
            .with_disabled(true),
    );
    host.get_mut(list_id)
        .unwrap()
        .component_mut::<KeyedSelectableListContent>()
        .unwrap()
        .set_row_auxiliary_actions(disabled_actions);
    let _ = render_host(&mut host, &drawn);
    let _ = host.drain_action_records();
    let _ = host.event(&pointer_event(
        row_a_aux.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        row_a_aux.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    assert!(host.drain_action_records().is_empty());
}

#[test]
fn busy_row_replaces_both_actions_and_advances_only_while_visible() {
    use tekes_ui_controls::composition::ListRowAction;
    use tekes_ui_scene::Primitive;
    let (mut host, list_id, a, b, _, _) = build_fixture(0.0);
    let key = ListItemKey(1);
    let list = host
        .get_mut(list_id)
        .unwrap()
        .component_mut::<KeyedSelectableListContent>()
        .unwrap();
    list.set_row_auxiliary_actions(
        [(
            key,
            ListRowAction::new("direct", "tekes-pinned", "Unpin").with_always_visible(true),
        )]
        .into(),
    );
    let _ = host.set_keyed_list_selection(list_id, Some(key));
    let drawn = Rc::new(RefCell::new(Vec::new()));
    render_host(&mut host, &drawn);
    let list = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap();
    let more = list.trailing_action_rect_for_row(a).unwrap();
    let aux = list.auxiliary_action_rect_for_row(a).unwrap();
    let stale = list
        .semantic_parts()
        .into_iter()
        .find(|p| p.semantics.name == "Unpin: Row A")
        .unwrap()
        .index;
    let _ = host.event(&pointer_event(
        aux.center(),
        PointerPhase::Down,
        PointerButton::Primary,
    ));
    host.get_mut(list_id)
        .unwrap()
        .component_mut::<KeyedSelectableListContent>()
        .unwrap()
        .set_row_progress([(key, "Running".to_owned())].into());
    let _ = host.event(&pointer_event(
        aux.center(),
        PointerPhase::Up,
        PointerButton::Primary,
    ));
    let _ = host.event(&pointer_event(
        more.center(),
        PointerPhase::Move,
        PointerButton::Primary,
    ));
    let mut text = StubText::new(drawn.clone());
    let frame = Rect::new(0., 0., 240., 200.);
    let mut angles = vec![];
    for ms in [0, 250] {
        drawn.borrow_mut().clear();
        text.now_ms = Some(ms);
        text.requested = false;
        let mut scene = Scene::new();
        host.render(&mut scene, &mut text, frame, frame, Theme::DARK.into())
            .unwrap();
        assert!(text.requested);
        let turns: Vec<_> = scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::TransformedImage(i) => Some((i.rotation, i.quad.rect.center())),
                _ => None,
            })
            .collect();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].1, more.center());
        angles.push(turns[0].0);
        assert_eq!(
            drawn
                .borrow()
                .iter()
                .map(|x| x.0.as_str())
                .collect::<Vec<_>>(),
            ["tekes-progress"]
        );
    }
    assert_ne!(angles[0], angles[1]);
    let list = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap();
    assert!(list.auxiliary_action_rect_for_row(a).is_none());
    assert!(list.trailing_action_rect_for_row(a).is_none());
    assert!(list.trailing_action_rect_for_row(b).is_some());
    assert!(
        list.semantic_parts()
            .iter()
            .any(|p| p.semantics.selected && p.semantics.value.as_deref() == Some("Running"))
    );
    let _ = host.accessibility_action(list_id, Some(stale), AccessibilityAction::Press);
    assert!(
        !host
            .drain_action_records()
            .iter()
            .any(|r| matches!(r.payload, Some(ContentActionPayload::ListRowAction(_))))
    );
    host.get_mut(list_id)
        .unwrap()
        .component_mut::<KeyedSelectableListContent>()
        .unwrap()
        .set_row_progress(Default::default());
    drawn.borrow_mut().clear();
    text.requested = false;
    text.now_ms = Some(2000);
    host.render(
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Theme::DARK.into(),
    )
    .unwrap();
    let list = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap();
    assert_eq!(list.auxiliary_action_rect_for_row(a), Some(aux));
    assert_eq!(list.trailing_action_rect_for_row(a), Some(more));
    assert!(!drawn.borrow().iter().any(|x| x.0 == "tekes-progress"));
    assert!(!text.requested);
}

#[test]
fn hovering_a_list_button_highlights_only_its_own_slot() {
    use tekes_ui_controls::composition::ListRowAction;
    use tekes_ui_scene::Primitive;

    for theme in Theme::ALL {
        for selected in [false, true] {
            let (mut host, id, a, _, _, _) = build_fixture(0.0);
            let key = ListItemKey(1);
            host.get_mut(id)
                .unwrap()
                .component_mut::<KeyedSelectableListContent>()
                .unwrap()
                .set_row_auxiliary_actions(
                    [(key, ListRowAction::new("direct", "tekes-pin", "Pin"))].into(),
                );
            if selected {
                let _ = host.set_keyed_list_selection(id, Some(key));
            }
            let drawn = Rc::new(RefCell::new(Vec::new()));
            render_host(&mut host, &drawn);
            let list = host
                .get(id)
                .unwrap()
                .component::<KeyedSelectableListContent>()
                .unwrap();
            let aux = list.auxiliary_action_rect_for_row(a).unwrap();
            let menu = list.trailing_action_rect_for_row(a).unwrap();
            for target in [Some(aux), Some(menu), None] {
                let point = target.map_or(Point::new(50., aux.center().y), |r| r.center());
                let _ = host.event(&pointer_event(
                    point,
                    PointerPhase::Move,
                    PointerButton::Primary,
                ));
                let mut scene = Scene::new();
                let frame = Rect::new(0., 0., 240., 200.);
                let mut text = StubText::new(drawn.clone());
                host.render(&mut scene, &mut text, frame, frame, theme.into())
                    .unwrap();
                for slot in [aux, menu] {
                    let painted = scene.primitives().iter().any(|p| {
                        matches!(p,
                        Primitive::Quad(q) if q.rect == slot && q.fill.a > 0.)
                    });
                    assert_eq!(
                        painted,
                        target == Some(slot),
                        "{theme:?} selected={selected}"
                    );
                }
            }
        }
    }
}
