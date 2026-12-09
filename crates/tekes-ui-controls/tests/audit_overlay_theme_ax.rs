#[path = "support/coretext.rs"]
mod support;

use support::Text as CoreText;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ScrollArea, TextSurfaceHost,
    composition::*,
    extended::{
        ComboBox, CommandPalette, KeyedListItem, KeyedListSnapshot, ListBudget, ListDatasetKey,
        ListItemKey,
    },
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Point, Primitive, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal, surface_palette::resolve_surface};

struct RecordingRenderer {
    inner: CoreText,
    drawn_text: Vec<(String, Rgba)>,
    drawn_icons: Vec<(String, Rgba)>,
}

impl RecordingRenderer {
    fn new() -> Self {
        let mut inner = CoreText::new(1.0);
        inner.services = true;
        Self {
            inner,
            drawn_text: Vec::new(),
            drawn_icons: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.drawn_text.clear();
        self.drawn_icons.clear();
    }
}

impl IconRenderer for RecordingRenderer {
    fn prepare_icon(
        &mut self,
        name: &str,
        _: f32,
        _: f32,
        tint: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        self.drawn_icons.push((name.to_owned(), tint));
        Ok(IconImage::new(ImageId(7), std::rc::Rc::new(())))
    }
    fn draw_icon(&mut self, _: &mut Scene, name: &str, _: Rect, tint: Rgba) {
        self.drawn_icons.push((name.to_owned(), tint));
    }
}

impl ButtonTextRenderer for RecordingRenderer {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(self)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        self.inner.measure(text, role, max_width)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        self.inner.text_surface_host()
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.inner.resolved_font_size(role)
    }
    fn motion_context(&self) -> Option<tekes_ui_controls::ControlMotionContext> {
        self.inner.motion_context()
    }
    fn backing_scale(&self) -> f32 {
        self.inner.backing_scale()
    }
    fn draw(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        frame: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.drawn_text.push((text.to_owned(), ink));
        self.inner.draw(scene, text, role, frame, align, ink);
    }
}

fn render_host(
    host: &mut ContentHost,
    text: &mut RecordingRenderer,
    rect: Rect,
    theme: Theme,
) -> Scene {
    let mut scene = Scene::new();
    host.render(&mut scene, text, rect, rect, theme.into())
        .unwrap();
    scene
}

fn find_semantics(nodes: &[SemanticNode], id: ComponentId) -> &SemanticNode {
    nodes.iter().find(|n| n.id == id).unwrap()
}

// --- #469: CommandPalette, Popover Dismiss, MenuContent SetExpanded/Press, Legacy SelectableList ---

#[test]
fn command_palette_closed_trigger_exposes_focus_and_routes_ax_focus() {
    const ROOT: ComponentId = ComponentId(1);
    const PALETTE: ComponentId = ComponentId(2);
    const TRIGGER: ComponentId = ComponentId(3);
    const QUERY: ComponentId = ComponentId(4);

    let palette = CommandPaletteContent::new(
        Content::new(TRIGGER, TextContent::new("Run Command")),
        Content::new(QUERY, TextFieldContent::new("Query", "")),
        CommandPalette {
            combo: ComboBox {
                items: vec!["Build".into(), "Test".into()],
                ..Default::default()
            },
        },
    );
    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        StackContent::vertical(8.0, vec![Content::new(PALETTE, palette)]),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 400., 300.),
        Theme::LIGHT,
    );

    let sem = host.semantics();
    let node = find_semantics(&sem, PALETTE);
    assert_eq!(node.parts.len(), 1);
    assert_eq!(node.parts[0].index, usize::MAX);
    assert!(!node.parts[0].focused);

    let resp = host.accessibility_action(PALETTE, Some(usize::MAX), AccessibilityAction::Focus);
    assert!(resp.consumed);
    assert_eq!(host.focused(), Some(PALETTE));
    let sem = host.semantics();
    assert!(find_semantics(&sem, PALETTE).parts[0].focused);

    assert!(host.focus(None, false));
    assert_eq!(host.focused(), None);
    let sem = host.semantics();
    assert!(!find_semantics(&sem, PALETTE).parts[0].focused);

    let press = host.accessibility_action(PALETTE, Some(usize::MAX), AccessibilityAction::Press);
    assert!(press.consumed);
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 400., 300.),
        Theme::LIGHT,
    );
    assert!(
        host.get(PALETTE)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(host.focused(), Some(QUERY));
}

#[test]
fn popover_dismiss_part_accepts_ax_focus_and_press() {
    const ROOT: ComponentId = ComponentId(10);
    const ANCHOR: ComponentId = ComponentId(11);
    const POPOVER: ComponentId = ComponentId(12);
    const BODY: ComponentId = ComponentId(13);

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![
                Content::new(ANCHOR, Button::new("Anchor")),
                Content::new(
                    POPOVER,
                    PopoverContent::new("Inspector", Content::new(BODY, Button::new("Inside")))
                        .with_initial_focus(Some(BODY)),
                ),
            ],
        ),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    let viewport = Rect::new(0., 0., 400., 300.);
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    let _ = host.show_popover(POPOVER, ANCHOR).unwrap();
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert_eq!(host.focused(), Some(BODY));

    let sem = host.semantics();
    let dismiss = find_semantics(&sem, POPOVER)
        .parts
        .iter()
        .find(|p| p.index == 0)
        .expect("Dismiss semantic part");
    assert_eq!(dismiss.semantics.name, "Dismiss");
    assert!(!dismiss.focused);

    let resp = host.accessibility_action(POPOVER, Some(0), AccessibilityAction::Focus);
    assert!(resp.consumed);
    assert_eq!(host.focused(), Some(POPOVER));
    let sem = host.semantics();
    assert!(find_semantics(&sem, POPOVER).parts[0].focused);

    let press = host.accessibility_action(POPOVER, Some(0), AccessibilityAction::Press);
    assert!(press.consumed);
    assert!(
        !host
            .get(POPOVER)
            .unwrap()
            .component::<PopoverContent>()
            .unwrap()
            .is_open()
    );
}

#[test]
fn menu_content_handles_set_expanded_and_press_toggle_for_plain_and_declared() {
    const ROOT: ComponentId = ComponentId(20);
    const PLAIN: ComponentId = ComponentId(21);
    const DECLARED: ComponentId = ComponentId(22);

    let plain = MenuContent::new("Plain", vec!["One".into(), "Two".into()]);
    let mut declared = MenuContent::new("Declared", vec![]);
    declared
        .set_entries(vec![
            MenuEntry::item("a", "Alpha"),
            MenuEntry::item("b", "Beta"),
        ])
        .unwrap();

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![Content::new(PLAIN, plain), Content::new(DECLARED, declared)],
        ),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 400., 300.),
        Theme::LIGHT,
    );

    for menu_id in [PLAIN, DECLARED] {
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let open = host.accessibility_action(menu_id, None, AccessibilityAction::SetExpanded(true));
        assert!(open.consumed && open.changed);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let open_again =
            host.accessibility_action(menu_id, None, AccessibilityAction::SetExpanded(true));
        assert!(open_again.consumed && !open_again.changed);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let toggle_close = host.accessibility_action(menu_id, None, AccessibilityAction::Press);
        assert!(toggle_close.consumed && toggle_close.changed);
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let toggle_open = host.accessibility_action(menu_id, None, AccessibilityAction::Press);
        assert!(toggle_open.consumed && toggle_open.changed);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let close =
            host.accessibility_action(menu_id, None, AccessibilityAction::SetExpanded(false));
        assert!(close.consumed && close.changed);
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let close_again =
            host.accessibility_action(menu_id, None, AccessibilityAction::SetExpanded(false));
        assert!(close_again.consumed && !close_again.changed);
    }
}

#[test]
fn legacy_selectable_list_exposes_focused_row_and_handles_ax_focus() {
    const ROOT: ComponentId = ComponentId(30);
    const LIST: ComponentId = ComponentId(31);

    let list = SelectableListContent::new(
        "Legacy",
        vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
    );
    let mut host = ContentHost::new(Content::new(
        ROOT,
        ListContent::scrollable("S", ComponentId(32), vec![Content::new(LIST, list)]),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 300., 300.),
        Theme::LIGHT,
    );

    let sem = host.semantics();
    let parts = &find_semantics(&sem, LIST).parts;
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|p| !p.focused));

    let resp = host.accessibility_action(LIST, Some(2), AccessibilityAction::Focus);
    assert!(resp.consumed);
    assert_eq!(host.focused(), Some(LIST));
    let sem = host.semantics();
    let parts = &find_semantics(&sem, LIST).parts;
    assert!(!parts[0].focused);
    assert!(!parts[1].focused);
    assert!(parts[2].focused);
    assert_eq!(
        host.get(LIST)
            .unwrap()
            .component::<SelectableListContent>()
            .unwrap()
            .model
            .selected,
        None
    );

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Up,
            down: true,
        })
        .consumed
    );
    let sem = host.semantics();
    let parts = &find_semantics(&sem, LIST).parts;
    assert!(parts[1].focused);
    assert!(!parts[2].focused);
}

// --- #470: ScrollContent dropdown bounds for Select, ComboBox, CommandPalette ---

fn short_scroll_host(control: Content) -> ContentHost {
    const ROOT: ComponentId = ComponentId(40);
    const SCROLL: ComponentId = ComponentId(41);
    const STACK: ComponentId = ComponentId(42);
    const TOP_SPACER: ComponentId = ComponentId(43);
    const BOTTOM_SPACER: ComponentId = ComponentId(44);

    let scroll = ScrollContent::new(
        ScrollArea::default(),
        Content::new(
            STACK,
            StackContent::vertical(
                8.0,
                vec![
                    Content::new(TOP_SPACER, TextContent::new("Top\nLine2\nLine3\nLine4")),
                    control,
                    Content::new(
                        BOTTOM_SPACER,
                        TextContent::new("Bottom\nB2\nB3\nB4\nB5\nB6\nB7\nB8"),
                    ),
                ],
            ),
        ),
    )
    .with_viewport_height(Some(120.0));

    ContentHost::with_actions(Content::new(
        ROOT,
        StackContent::vertical(0.0, vec![Content::new(SCROLL, scroll)]),
    ))
    .unwrap()
}

#[test]
fn select_inside_short_scroll_renders_outside_scroll_viewport_and_cancels_when_scrolled_out() {
    const SELECT_ID: ComponentId = ComponentId(45);
    const SCROLL: ComponentId = ComponentId(41);

    let select = SelectContent::new(
        "Choices",
        vec![
            "Alpha".into(),
            "Beta".into(),
            "Gamma".into(),
            "Delta".into(),
            "Epsilon".into(),
        ],
    );
    let mut host = short_scroll_host(Content::new(SELECT_ID, select));
    let mut text = RecordingRenderer::new();
    let viewport = Rect::new(0., 0., 320., 500.);
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    let trigger_frame = host.get(SELECT_ID).unwrap().frame();
    assert!(
        trigger_frame.max_y() <= 120.0,
        "trigger starts inside 120px scroll"
    );

    assert!(host.focus(Some(SELECT_ID), true));
    assert!(
        host.accessibility_action(SELECT_ID, None, AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    let select_ref = host
        .get(SELECT_ID)
        .unwrap()
        .component::<SelectContent>()
        .unwrap();
    assert!(
        select_ref.model().menu.open,
        "popup must stay open inside 120px ScrollContent"
    );
    let popup = select_ref.layout().popup.as_ref().expect("popup layout");
    let popup_visible = popup.visible.expect("popup visible outside scroll clip");
    assert!(
        popup_visible.max_y() > 120.0,
        "popup should extend outside 120px scroll viewport: {popup_visible:?}"
    );
    let last_item_center = popup.items.last().unwrap().frame.center();
    assert!(last_item_center.y > 120.0);

    assert!(
        host.event(&ContentEvent::PointerDown(last_item_center))
            .consumed
    );
    let up = host.event(&ContentEvent::PointerUp(last_item_center));
    assert!(up.activated);
    assert_eq!(
        host.get(SELECT_ID)
            .unwrap()
            .component::<SelectContent>()
            .unwrap()
            .model()
            .selected,
        4
    );

    // Re-open, then scroll trigger completely out of view -> must auto-close.
    assert!(
        host.accessibility_action(SELECT_ID, None, AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(
        host.get(SELECT_ID)
            .unwrap()
            .component::<SelectContent>()
            .unwrap()
            .model()
            .menu
            .open
    );

    let scroll_pos = host.get(SCROLL).unwrap().frame().center();
    let scroll_resp = host.event(&ContentEvent::Scroll {
        position: scroll_pos,
        delta: Point::new(0., 220.),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.0,
    });
    assert!(scroll_resp.consumed);
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(host.get(SELECT_ID).unwrap().visible().is_none());
    assert!(
        !host
            .get(SELECT_ID)
            .unwrap()
            .component::<SelectContent>()
            .unwrap()
            .model()
            .menu
            .open,
        "popup must close once trigger scrolls out of ScrollContent"
    );
}

#[test]
fn combobox_inside_short_scroll_renders_outside_scroll_viewport_and_cancels_when_scrolled_out() {
    const COMBO_ID: ComponentId = ComponentId(46);
    const SCROLL: ComponentId = ComponentId(41);

    let combo = ComboBoxContent::new(
        "Filter",
        vec![
            "Apple".into(),
            "Apricot".into(),
            "Banana".into(),
            "Blueberry".into(),
            "Cherry".into(),
        ],
    );
    let mut host = short_scroll_host(Content::new(COMBO_ID, combo));
    let mut text = RecordingRenderer::new();
    let viewport = Rect::new(0., 0., 320., 500.);
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    assert!(host.focus(Some(COMBO_ID), true));
    assert!(
        host.accessibility_action(COMBO_ID, None, AccessibilityAction::SetExpanded(true))
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    let combo_ref = host
        .get(COMBO_ID)
        .unwrap()
        .component::<ComboBoxContent>()
        .unwrap();
    assert!(combo_ref.model().open);
    let popup = combo_ref.popup_layout().expect("combobox popup layout");
    let visible = popup
        .visible
        .expect("combobox popup visible outside scroll");
    assert!(visible.max_y() > 120.0, "combobox popup {visible:?}");

    let item_pt = popup.items.last().unwrap().frame.center();
    assert!(item_pt.y > 120.0);
    assert!(host.event(&ContentEvent::PointerDown(item_pt)).consumed);
    let up = host.event(&ContentEvent::PointerUp(item_pt));
    assert!(up.activated);
    assert_eq!(
        host.get(COMBO_ID)
            .unwrap()
            .component::<ComboBoxContent>()
            .unwrap()
            .model()
            .selected,
        Some(4)
    );

    assert!(
        host.accessibility_action(COMBO_ID, None, AccessibilityAction::SetExpanded(true))
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(
        host.get(COMBO_ID)
            .unwrap()
            .component::<ComboBoxContent>()
            .unwrap()
            .model()
            .open
    );

    let scroll_pos = host.get(SCROLL).unwrap().frame().center();
    host.event(&ContentEvent::Scroll {
        position: scroll_pos,
        delta: Point::new(0., 220.),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 2.0,
    });
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(host.get(COMBO_ID).unwrap().visible().is_none());
    assert!(
        !host
            .get(COMBO_ID)
            .unwrap()
            .component::<ComboBoxContent>()
            .unwrap()
            .model()
            .open,
        "combobox popup must close once trigger scrolls out of ScrollContent"
    );
}

#[test]
fn command_palette_inside_short_scroll_renders_outside_scroll_viewport_and_cancels_when_scrolled_out()
 {
    const CMD_ID: ComponentId = ComponentId(47);
    const TRIGGER_ID: ComponentId = ComponentId(48);
    const QUERY_ID: ComponentId = ComponentId(49);
    const SCROLL: ComponentId = ComponentId(41);

    let cmd = CommandPaletteContent::new(
        Content::new(TRIGGER_ID, TextContent::new("Commands")),
        Content::new(QUERY_ID, TextFieldContent::new("Query", "")),
        CommandPalette {
            combo: ComboBox {
                items: vec![
                    "Open File".into(),
                    "Save All".into(),
                    "Format Document".into(),
                    "Toggle Terminal".into(),
                ],
                ..Default::default()
            },
        },
    );
    let mut host = short_scroll_host(Content::new(CMD_ID, cmd));
    let mut text = RecordingRenderer::new();
    let viewport = Rect::new(0., 0., 360., 500.);
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    assert!(
        host.accessibility_action(CMD_ID, Some(usize::MAX), AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);

    assert!(
        host.get(CMD_ID)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .is_open()
    );
    assert!(
        host.get(QUERY_ID).unwrap().visible().is_some(),
        "floating query input must remain visible outside 120px ScrollContent"
    );
    let popup = host
        .get(CMD_ID)
        .unwrap()
        .component::<CommandPaletteContent>()
        .unwrap()
        .options()
        .layout()
        .expect("command palette options layout");
    let visible = popup.visible.expect("command palette popup visible");
    assert!(visible.max_y() > 120.0, "command popup {visible:?}");

    let item_pt = popup.items.last().unwrap().frame.center();
    assert!(item_pt.y > 120.0);
    assert!(host.event(&ContentEvent::PointerDown(item_pt)).consumed);
    let up = host.event(&ContentEvent::PointerUp(item_pt));
    assert!(up.activated);
    assert_eq!(
        host.get(CMD_ID)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .model
            .combo
            .selected,
        Some(3)
    );

    // Re-open, then scroll trigger completely out of view -> must auto-close.
    assert!(
        host.accessibility_action(CMD_ID, Some(usize::MAX), AccessibilityAction::Press)
            .consumed
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(
        host.get(CMD_ID)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .is_open()
    );

    assert!(
        host.get_mut(SCROLL)
            .unwrap()
            .component_mut::<ScrollContent>()
            .unwrap()
            .scroll_by(0., 220.)
    );
    render_host(&mut host, &mut text, viewport, Theme::LIGHT);
    assert!(host.get(CMD_ID).unwrap().visible().is_none());
    assert!(
        !host
            .get(CMD_ID)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .is_open(),
        "command palette must close once trigger scrolls out of ScrollContent"
    );
}

// --- #472: ContentTheme::with_palette, ThemeScopeContent, DialogContent::try_present, repaint_current ---

#[test]
fn theme_scope_and_with_palette_reset_inherited_foreground_and_dialog_uses_dialog_theme_palette() {
    let dark_palette: Palette = Theme::DARK.into();
    let light_palette: Palette = Theme::LIGHT.into();

    let switched = ContentTheme::from(dark_palette)
        .with_foreground(Some(Rgba::rgb8(1, 2, 3)))
        .with_icon_foreground(Some(Rgba::rgb8(4, 5, 6)))
        .with_palette(light_palette);
    assert_eq!(switched.palette(), light_palette);
    assert_eq!(switched.foreground(), None);
    assert_eq!(switched.icon_foreground(), None);

    let expected_light_text = resolve_surface(light_palette, "canvas", "content", "rest")
        .unwrap()
        .text;
    let expected_light_icon = resolve_surface(light_palette, "canvas", "content", "rest")
        .unwrap()
        .icon;

    // 1. Dark Button wrapping ThemeScopeContent(LIGHT) -> TextContent & IconContent use LIGHT colors.
    const ROOT: ComponentId = ComponentId(50);
    const BTN: ComponentId = ComponentId(51);
    const SCOPE: ComponentId = ComponentId(52);
    const INNER_STACK: ComponentId = ComponentId(53);
    const INNER_TEXT: ComponentId = ComponentId(54);
    const INNER_ICON: ComponentId = ComponentId(55);

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![Content::new(
                BTN,
                Button::new(Content::new(
                    SCOPE,
                    ThemeScopeContent::new(
                        light_palette,
                        Content::new(
                            INNER_STACK,
                            StackContent::horizontal(
                                4.0,
                                vec![
                                    Content::new(INNER_TEXT, TextContent::new("ScopedLabel")),
                                    Content::new(
                                        INNER_ICON,
                                        IconContent::new("tekes-expand").unwrap(),
                                    ),
                                ],
                            ),
                        ),
                    ),
                ))
                .with_accessible_name("Scoped Action"),
            )],
        ),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 300., 200.),
        Theme::DARK,
    );

    let (_, text_ink) = text
        .drawn_text
        .iter()
        .find(|(label, _)| label == "ScopedLabel")
        .expect("ScopedLabel drawn");
    assert_eq!(*text_ink, expected_light_text);
    let (_, icon_ink) = text
        .drawn_icons
        .iter()
        .find(|(name, _)| name == "tekes-expand")
        .expect("icon drawn");
    assert_eq!(*icon_ink, expected_light_icon);

    // 2. Dark KeyedSelectableListContent row slot wrapping ThemeScopeContent(LIGHT).
    const LIST_ID: ComponentId = ComponentId(56);
    let snap = KeyedListSnapshot {
        dataset: ListDatasetKey(9),
        items: vec![KeyedListItem {
            key: ListItemKey(1),
            name: "Row1".into(),
        }],
        display_items: vec![ListItemKey(1)],
    };
    let mut rows = vec![ListRowDisplay {
        key: ListItemKey(1),
        row_id: ComponentId(57),
        display: ListDisplayUpdate::Replace(Content::new(
            ComponentId(58),
            ThemeScopeContent::new(
                light_palette,
                Content::new(ComponentId(59), TextContent::new("ScopedRow")),
            ),
        )),
    }];
    let list = KeyedSelectableListContent::new(
        "Rows",
        &snap,
        &mut rows,
        ListBudget {
            max_items: 10,
            max_display_items: 10,
            max_utf8_bytes: 10_000,
            max_staging_units: 10_000,
        },
    )
    .unwrap();
    let mut list_host = ContentHost::new(Content::new(LIST_ID, list)).unwrap();
    text.clear();
    render_host(
        &mut list_host,
        &mut text,
        Rect::new(0., 0., 300., 200.),
        Theme::DARK,
    );
    let (_, row_ink) = text
        .drawn_text
        .iter()
        .find(|(label, _)| label == "ScopedRow")
        .expect("ScopedRow drawn");
    assert_eq!(*row_ink, expected_light_text);

    // 3. DialogContent inside ThemeScopeContent under outer DARK theme must use dialog_theme.palette().
    const MODAL_ROOT: ComponentId = ComponentId(60);
    const DIALOG_SCOPE: ComponentId = ComponentId(61);
    const DIALOG_ID: ComponentId = ComponentId(62);
    let dialog = DialogContent::new(
        "Confirm",
        Content::new(ComponentId(63), TextContent::new("DialogTitle")),
        Content::new(ComponentId(64), TextContent::new("DialogBody")),
        DialogContent::actions_row(
            ComponentId(65),
            vec![Content::new(ComponentId(66), Button::new("OK"))],
        ),
    );
    let mut dialog_host = ContentHost::new(Content::new(
        MODAL_ROOT,
        ModalViewportContent::new(vec![Content::new(
            DIALOG_SCOPE,
            ThemeScopeContent::new(light_palette, Content::new(DIALOG_ID, dialog)),
        )]),
    ))
    .unwrap();
    dialog_host.show_dialog(DIALOG_ID).unwrap();
    let rect = Rect::new(0., 0., 400., 300.);
    text.clear();
    let light_scene = render_host(&mut dialog_host, &mut text, rect, Theme::DARK);
    let (_, dialog_title_ink) = text
        .drawn_text
        .iter()
        .find(|(label, _)| label == "DialogTitle")
        .expect("DialogTitle drawn");
    assert_eq!(*dialog_title_ink, expected_light_text);

    // Switching ThemeScopeContent to DARK while outer Theme::DARK stays identical must invalidate
    // DialogContent::try_present's context key and repaint with the DARK modal surface.
    dialog_host
        .get_mut(DIALOG_SCOPE)
        .unwrap()
        .component_mut::<ThemeScopeContent>()
        .unwrap()
        .set_palette(dark_palette);
    text.clear();
    let dark_scene = render_host(&mut dialog_host, &mut text, rect, Theme::DARK);
    let quad_colors = |scene: &Scene| -> Vec<Rgba> {
        scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) | Primitive::KeyedQuad { quad: q, .. } => Some(q.fill),
                _ => None,
            })
            .collect()
    };
    assert_ne!(
        quad_colors(&light_scene),
        quad_colors(&dark_scene),
        "DialogContent::try_present must key and paint with dialog_theme.palette()"
    );
}

#[test]
fn repaint_current_rejects_dirty_host() {
    const ROOT: ComponentId = ComponentId(70);
    const BTN: ComponentId = ComponentId(71);

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(0.0, vec![Content::new(BTN, Button::new("Action"))]),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    let rect = Rect::new(0., 0., 240., 120.);
    render_host(&mut host, &mut text, rect, Theme::LIGHT);

    assert!(
        host.repaint_current(
            &mut Scene::new(),
            &mut text,
            rect,
            rect,
            Theme::LIGHT.into()
        )
        .is_ok()
    );

    host.clear_dialog_presentation();
    assert!(host.has_visual_changes());
    assert!(
        host.repaint_current(
            &mut Scene::new(),
            &mut text,
            rect,
            rect,
            Theme::LIGHT.into()
        )
        .is_err(),
        "repaint_current must reject a dirty host"
    );
}

// --- #473: ContentHost::with_actions & NumberFieldContent::set_draft_text ---

#[test]
fn content_host_with_actions_records_actions_while_new_remains_disabled() {
    const ROOT: ComponentId = ComponentId(80);
    const BTN: ComponentId = ComponentId(81);

    let make_tree = || {
        Content::new(
            ROOT,
            StackContent::vertical(0.0, vec![Content::new(BTN, Button::new("Save"))]),
        )
    };
    let mut text = RecordingRenderer::new();
    let rect = Rect::new(0., 0., 200., 100.);

    let mut default_host = ContentHost::new(make_tree()).unwrap();
    render_host(&mut default_host, &mut text, rect, Theme::LIGHT);
    assert!(
        default_host
            .accessibility_action(BTN, None, AccessibilityAction::Press)
            .activated
    );
    assert!(
        default_host.drain_action_records().is_empty(),
        "ContentHost::new must keep action recording disabled by default"
    );

    let mut actions_host = ContentHost::with_actions(make_tree()).unwrap();
    render_host(&mut actions_host, &mut text, rect, Theme::LIGHT);
    assert!(
        actions_host
            .accessibility_action(BTN, None, AccessibilityAction::Press)
            .activated
    );
    let records = actions_host.drain_action_records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].action.target, BTN);
    assert_eq!(records[0].action.kind, ContentActionKind::Activate);
}

#[test]
fn number_field_set_draft_text_preserves_focus_and_rejects_composition() {
    let mut field = NumberFieldContent::new(
        "Count",
        10.0,
        0.0,
        100.0,
        1.0,
        DecimalNumberFormat::default(),
    )
    .unwrap();
    assert!(!field.edit_state().focused);
    assert!(field.set_draft_text("abc"));
    let state = field.edit_state();
    assert!(!state.focused);
    assert_eq!(state.text, "abc");
    assert_eq!(state.committed_value, 10.0);
    assert_eq!(state.validation, NumberValidation::Invalid);
    assert!(!field.has_value_changes());

    // Preedit composition rejects draft text injection.
    field.set_focus(true, true);
    assert!(
        field
            .event(&ContentEvent::Preedit {
                text: "ni".into(),
                selection: 2..2,
                clauses: vec![],
                replacement: None,
            })
            .consumed
    );
    assert!(field.composing());
    assert!(!field.set_draft_text("999"));
    assert_eq!(field.edit_state().text, "abcni");
}

#[test]
fn tab_strip_and_tabs_expose_selected_state_and_support_ax_press_and_focus() {
    const ROOT: ComponentId = ComponentId(90);
    const STRIP: ComponentId = ComponentId(91);
    const TABS: ComponentId = ComponentId(92);

    let strip = TabStripContent::new(
        vec![
            TabStripItem {
                label: Content::new(ComponentId(93), TextContent::new("First")),
                name: "First".into(),
                closable: false,
            },
            TabStripItem {
                label: Content::new(ComponentId(94), TextContent::new("Second")),
                name: "Second".into(),
                closable: false,
            },
        ],
        0,
    );
    let tabs = TabsContent::new(
        vec![
            TabItem::new(
                Content::new(ComponentId(95), TextContent::new("TabA")),
                Content::new(ComponentId(96), TextContent::new("PanelA")),
            ),
            TabItem::new(
                Content::new(ComponentId(97), TextContent::new("TabB")),
                Content::new(ComponentId(98), TextContent::new("PanelB")),
            ),
        ],
        0,
    );

    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![Content::new(STRIP, strip), Content::new(TABS, tabs)],
        ),
    ))
    .unwrap();
    let mut text = RecordingRenderer::new();
    render_host(
        &mut host,
        &mut text,
        Rect::new(0., 0., 400., 300.),
        Theme::LIGHT,
    );

    let sem = host.semantics();
    let strip_node = find_semantics(&sem, STRIP);
    assert_eq!(strip_node.parts[0].semantics.role, ContentRole::Tab);
    assert!(strip_node.parts[0].semantics.selected);
    assert!(!strip_node.parts[1].semantics.selected);

    assert!(
        host.accessibility_action(STRIP, Some(1), AccessibilityAction::Focus)
            .consumed
    );
    assert_eq!(host.focused(), Some(STRIP));
    assert!(find_semantics(&host.semantics(), STRIP).parts[1].focused);

    let press_strip = host.accessibility_action(STRIP, Some(1), AccessibilityAction::Press);
    assert!(press_strip.activated);

    let tabs_sem = host.semantics();
    let tabs_node = find_semantics(&tabs_sem, TABS);
    assert_eq!(tabs_node.parts[0].semantics.role, ContentRole::Tab);
    assert!(tabs_node.parts[0].semantics.selected);
    assert!(!tabs_node.parts[1].semantics.selected);

    assert!(
        host.accessibility_action(TABS, Some(1), AccessibilityAction::Focus)
            .consumed
    );
    assert_eq!(host.focused(), Some(TABS));
    assert!(find_semantics(&host.semantics(), TABS).parts[1].focused);

    let press_tabs = host.accessibility_action(TABS, Some(1), AccessibilityAction::Press);
    assert!(press_tabs.activated);
    assert_eq!(
        host.get(TABS)
            .unwrap()
            .component::<TabsContent>()
            .unwrap()
            .selected(),
        1
    );
    assert!(
        find_semantics(&host.semantics(), TABS).parts[1]
            .semantics
            .selected
    );
}
