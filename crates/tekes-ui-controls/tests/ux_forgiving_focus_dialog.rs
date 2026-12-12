use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
    composition::*,
    extended::{Axis, ComboBox, CommandPalette},
    layout_view::FilteredMenuView,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::model::{Line, Paragraph};
use tekes_ui_tokens::{Rgba, Theme, proposal};

#[derive(Default)]
struct StubText {
    drawn: Vec<String>,
}

impl StubText {
    fn paragraph(text: &str, role: proposal::TextRole, width: f32) -> Paragraph {
        let char_w = 7.0_f64;
        let line_h = f64::from(role.style().line_height);
        let natural = text.chars().count() as f64 * char_w;
        let max_w = if width.is_finite() && width > 0.0 {
            f64::from(width)
        } else {
            natural.max(char_w)
        };
        let para_w = natural.min(max_w);
        let u16_len = text.encode_utf16().count();
        Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..u16_len,
                bytes: 0..text.len(),
                ascent: line_h * 0.8,
                descent: line_h * 0.2,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: line_h * 0.8,
                width: para_w,
                width_trimmed: para_w,
                runs: vec![],
                carets: (0..=u16_len)
                    .map(|i| (i, (i as f64 * char_w).min(para_w)))
                    .collect(),
                graphemes: vec![],
                has_newline: false,
            }],
            height: line_h,
            width: para_w,
            default_line_height: line_h,
            fonts: vec![],
            utf16_len: u16_len,
        }
    }
}

impl TextSurfaceTextRenderer for StubText {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
}

impl TextSurfaceHost for StubText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        Rc::new(Self::paragraph(text, role, width.unwrap_or(f32::MAX)))
    }
}

impl ButtonTextRenderer for StubText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let p = Self::paragraph(text, role, max_width);
        Size::new(p.width as f32, p.height as f32)
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        _: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.drawn.push(text.to_owned());
    }
}

fn render(host: &mut ContentHost, text: &mut StubText) -> Scene {
    let mut scene = Scene::new();
    let frame = Rect::new(0.0, 0.0, 640.0, 480.0);
    host.render(&mut scene, text, frame, frame, Theme::LIGHT.into())
        .unwrap();
    scene
}

#[test]
fn number_field_forgiving_input_parses_fullwidth_and_grouping_commas() {
    let strict = DecimalNumberFormat::default();
    assert_eq!(strict.parse("１２５"), Err(NumberParseError::Invalid));

    let forgiving = DecimalNumberFormat { suffix: "%".into() }.with_forgiving_input(true);
    assert_eq!(forgiving.parse("１００"), Ok(100.0));
    assert_eq!(forgiving.parse("１００%"), Ok(100.0));
    assert_eq!(forgiving.parse("1,200"), Ok(1200.0));
    assert_eq!(forgiving.parse("－１，２００．５%"), Ok(-1200.5));
    assert_eq!(forgiving.parse("1,2"), Err(NumberParseError::Invalid));
    assert_eq!(forgiving.parse("－"), Err(NumberParseError::Incomplete));

    const NUM: ComponentId = ComponentId(47801);
    let field = NumberFieldContent::new(
        "Scale",
        100.0,
        0.0,
        2000.0,
        10.0,
        DecimalNumberFormat { suffix: "%".into() },
    )
    .unwrap()
    .with_forgiving_input(true);
    let mut host = ContentHost::new(Content::new(NUM, field)).unwrap();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    assert!(host.focus(Some(NUM), true));

    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("１００".into()));
    assert_eq!(
        host.get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap()
            .validation(),
        NumberValidation::Valid(100.0)
    );

    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("1,200%".into()));
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        })
        .activated
    );
    assert_eq!(
        host.get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap()
            .value(),
        1200.0
    );
}

#[test]
fn number_field_deferred_validation_suppresses_intermediate_errors_while_focused() {
    const NUM: ComponentId = ComponentId(47802);
    let field = NumberFieldContent::new(
        "Zoom",
        100.0,
        50.0,
        300.0,
        10.0,
        DecimalNumberFormat::default(),
    )
    .unwrap()
    .with_forgiving_input(true)
    .with_deferred_validation(true);
    let mut host = ContentHost::new(Content::new(NUM, field)).unwrap();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    assert!(host.focus(Some(NUM), true));

    // Clearing the field or typing an intermediate out-of-range prefix while focused
    // must not flash red error state or report AX invalid.
    for (draft, expected) in [
        ("", NumberValidation::Incomplete),
        ("1", NumberValidation::OutOfRange),
        ("12", NumberValidation::OutOfRange),
    ] {
        host.accessibility_action(NUM, None, AccessibilityAction::SetValue(draft.into()));
        let nf = host
            .get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap();
        assert_eq!(nf.validation(), expected);
        assert!(
            !host.text_surface(NUM).unwrap().error(),
            "focused draft {draft:?} must not mark surface.error"
        );
        assert!(
            !nf.semantics().invalid,
            "focused draft {draft:?} must not mark semantics.invalid"
        );
    }

    // Pressing Enter (Submit) triggers strict validation error even while focused.
    host.event(&ContentEvent::Key {
        key: ControlKey::Enter,
        down: true,
    });
    assert!(host.text_surface(NUM).unwrap().error());
    assert!(
        host.get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap()
            .semantics()
            .invalid
    );

    // Completing the valid value clears the error immediately.
    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("120".into()));
    assert!(!host.text_surface(NUM).unwrap().error());
    assert!(
        !host
            .get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap()
            .semantics()
            .invalid
    );

    // Blurring with an out-of-range draft triggers strict validation error.
    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("10".into()));
    assert!(!host.text_surface(NUM).unwrap().error());
    host.focus(None, false);
    assert!(host.text_surface(NUM).unwrap().error());
    assert!(
        host.get(NUM)
            .unwrap()
            .component::<NumberFieldContent>()
            .unwrap()
            .semantics()
            .invalid
    );

    // Invalid syntax still warns immediately, and valid input recovers immediately.
    host.focus(Some(NUM), true);
    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("abc".into()));
    assert!(host.text_surface(NUM).unwrap().error());
    host.accessibility_action(NUM, None, AccessibilityAction::SetValue("100".into()));
    assert!(!host.text_surface(NUM).unwrap().error());
}

#[test]
fn combobox_fuzzy_matching_and_empty_state_rows() {
    let mut combo = ComboBox {
        items: vec![
            "Open recent".into(),
            "Open settings".into(),
            "Create workspace".into(),
            "Close tab".into(),
        ],
        ..Default::default()
    };
    combo.set_query(" settings ");
    assert_eq!(combo.filtered(), vec![1]);
    combo.set_query("set open");
    assert_eq!(combo.filtered(), vec![1]);
    combo.set_query("opset");
    assert_eq!(combo.filtered(), vec![1]);
    let acronym_combo = ComboBox {
        items: vec![
            "Open recent".into(),
            "Open settings".into(),
            "Create workspace".into(),
        ],
        query: "os".into(),
        ..Default::default()
    };
    assert_eq!(acronym_combo.filtered().first().copied(), Some(1));

    // FilteredMenuView with explicit empty_label keeps the popup open with a disabled row.
    let mut menu_view = FilteredMenuView::new().with_empty_label("No matching items");
    let mut text = StubText::default();
    let layout = menu_view
        .render(
            &mut Scene::new(),
            &mut text,
            &[],
            &[],
            None,
            true,
            Rect::new(20.0, 20.0, 220.0, 36.0),
            Rect::new(0.0, 0.0, 480.0, 360.0),
            None,
            Theme::LIGHT.into(),
            proposal::TextRole::UiBody,
            false,
        )
        .expect("empty state popup remains visible");
    assert_eq!(layout.items.len(), 1);
    assert!(text.drawn.iter().any(|s| s == "No matching items"));
    assert_eq!(menu_view.original_index(0), None);
    let empty_center = layout.items[0].frame.center();
    menu_view.pointer_down(empty_center);
    assert_eq!(format!("{:?}", menu_view.pointer_up(empty_center)), "None");

    // CommandPaletteContent with empty_label stays open and non-selectable on 0 matches.
    const PAL: ComponentId = ComponentId(47803);
    const PAL_TRIGGER: ComponentId = ComponentId(47804);
    const PAL_QUERY: ComponentId = ComponentId(47805);
    let palette = CommandPaletteContent::new(
        Content::new(PAL_TRIGGER, TextContent::new("Commands")),
        Content::new(PAL_QUERY, TextFieldContent::new("Query", "")),
        CommandPalette {
            combo: ComboBox {
                items: vec!["Open settings".into(), "Create workspace".into()],
                ..Default::default()
            },
        },
    )
    .with_empty_label("No matching items");
    let mut host = ContentHost::with_actions(Content::new(PAL, palette)).unwrap();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    assert!(
        host.get_mut(PAL)
            .unwrap()
            .component_mut::<CommandPaletteContent>()
            .unwrap()
            .open()
    );
    render(&mut host, &mut text);
    host.event(&ContentEvent::Commit {
        text: "zzzz".into(),
        replacement: None,
    });
    text.drawn.clear();
    render(&mut host, &mut text);
    assert!(text.drawn.iter().any(|s| s == "No matching items"));
    let pal = host
        .get(PAL)
        .unwrap()
        .component::<CommandPaletteContent>()
        .unwrap();
    assert!(pal.is_open());
    assert!(pal.options().layout().is_some());
    assert!(
        host.semantics()
            .iter()
            .flat_map(|n| &n.parts)
            .all(|p| p.semantics.role != ContentRole::MenuItem)
    );
    host.event(&ContentEvent::Key {
        key: ControlKey::Enter,
        down: true,
    });
    assert!(
        host.get(PAL)
            .unwrap()
            .component::<CommandPaletteContent>()
            .unwrap()
            .is_open()
    );
    assert!(host.drain_action_records().is_empty());
}

#[test]
fn popover_restore_focus_falls_back_to_adjacent_surviving_sibling() {
    const ROOT: ComponentId = ComponentId(48201);
    const TOP: ComponentId = ComponentId(48202);
    const LIST: ComponentId = ComponentId(48203);
    const BTN1: ComponentId = ComponentId(48204);
    const BTN2: ComponentId = ComponentId(48205);
    const BTN3: ComponentId = ComponentId(48206);
    const POP: ComponentId = ComponentId(48207);
    const POP_ACTION: ComponentId = ComponentId(48208);

    let build_host = || {
        let mut popup =
            PopoverContent::new("Actions", Content::new(POP_ACTION, Button::new("Apply")))
                .with_initial_focus(Some(POP_ACTION));
        popup.set_dismiss_visible(false);
        ContentHost::new(Content::new(
            ROOT,
            StackContent::vertical(
                8.0,
                vec![
                    Content::new(TOP, Button::new("Top unrelated")),
                    Content::new(
                        LIST,
                        StackContent::vertical(
                            4.0,
                            vec![
                                Content::new(BTN1, Button::new("Item 1")),
                                Content::new(BTN2, Button::new("Item 2")),
                                Content::new(BTN3, Button::new("Item 3")),
                            ],
                        ),
                    ),
                    Content::new(POP, popup),
                ],
            ),
        ))
        .unwrap()
    };

    // Case 1: middle trigger unmounted before close -> falls back to next sibling BTN3, not TOP.
    let mut host = build_host();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    assert!(host.focus(Some(BTN2), true));
    let session = host.show_popover(POP, BTN2).unwrap();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(POP_ACTION));
    host.remove(BTN2).unwrap();
    assert!(host.close_popover(session));
    assert_eq!(host.focused(), Some(BTN3));

    // Case 2: trailing trigger disabled before close -> falls back to previous sibling BTN2, not TOP.
    let mut host = build_host();
    render(&mut host, &mut text);
    assert!(host.focus(Some(BTN3), true));
    let session = host.show_popover(POP, BTN3).unwrap();
    render(&mut host, &mut text);
    host.get_mut(BTN3)
        .unwrap()
        .component_mut::<Button>()
        .unwrap()
        .set_disabled(true);
    assert!(host.close_popover(session));
    assert_eq!(host.focused(), Some(BTN2));
}

#[test]
fn dialog_initial_focus_and_destructive_friction() {
    const ROOT: ComponentId = ComponentId(48210);
    const DIALOG: ComponentId = ComponentId(48211);
    const HEADER: ComponentId = ComponentId(48212);
    const BODY: ComponentId = ComponentId(48213);
    const FOOTER: ComponentId = ComponentId(48214);
    const DELETE: ComponentId = ComponentId(48215);
    const CANCEL: ComponentId = ComponentId(48216);

    // 1. ButtonTone::Error first in footer -> opening focuses safe Cancel button, not Delete.
    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        ModalViewportContent::new(vec![Content::new(
            DIALOG,
            DialogContent::new(
                "Delete item",
                Content::new(HEADER, TextContent::new("Delete item?")),
                Content::new(BODY, TextContent::new("Cannot be undone")),
                DialogContent::actions_row(
                    FOOTER,
                    vec![
                        Content::new(DELETE, Button::new("Delete").with_tone(ButtonTone::Error)),
                        Content::new(CANCEL, Button::new("Cancel")),
                    ],
                ),
            ),
        )]),
    ))
    .unwrap();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    host.show_dialog(DIALOG).unwrap();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(CANCEL));
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        })
        .activated
    );
    let actions = host.drain_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].target, CANCEL);

    // 2. Explicit with_destructive_action prioritizes non-destructive sibling.
    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        ModalViewportContent::new(vec![Content::new(
            DIALOG,
            DialogContent::new(
                "Explicit destructive",
                Content::new(HEADER, TextContent::new("Reset workspace?")),
                Content::new(BODY, TextContent::new("Reset removes local state")),
                DialogContent::actions_row(
                    FOOTER,
                    vec![
                        Content::new(DELETE, Button::new("Reset")),
                        Content::new(CANCEL, Button::new("Keep")),
                    ],
                ),
            )
            .with_destructive_action(DELETE),
        )]),
    ))
    .unwrap();
    render(&mut host, &mut text);
    host.show_dialog(DIALOG).unwrap();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(CANCEL));

    // 3. Explicit with_initial_focus targets the requested control inside the dialog.
    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        ModalViewportContent::new(vec![Content::new(
            DIALOG,
            DialogContent::new(
                "Custom focus",
                Content::new(HEADER, TextContent::new("Confirm")),
                Content::new(BODY, Button::new("Inspect details")),
                DialogContent::actions_row(
                    FOOTER,
                    vec![
                        Content::new(DELETE, Button::new("Confirm")),
                        Content::new(CANCEL, Button::new("Cancel")),
                    ],
                ),
            )
            .with_initial_focus(BODY),
        )]),
    ))
    .unwrap();
    render(&mut host, &mut text);
    host.show_dialog(DIALOG).unwrap();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(BODY));

    // 4. Single destructive action dialog guards immediate Enter right after open.
    let mut host = ContentHost::with_actions(Content::new(
        ROOT,
        ModalViewportContent::new(vec![Content::new(
            DIALOG,
            DialogContent::new(
                "Only destructive",
                Content::new(HEADER, TextContent::new("Purge?")),
                Content::new(BODY, TextContent::new("Confirm purge")),
                Content::new(DELETE, Button::new("Purge").with_tone(ButtonTone::Error)),
            ),
        )]),
    ))
    .unwrap();
    render(&mut host, &mut text);
    host.show_dialog(DIALOG).unwrap();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(DELETE));
    let first_enter = host.event(&ContentEvent::Key {
        key: ControlKey::Enter,
        down: true,
    });
    assert!(!first_enter.activated);
    assert!(host.drain_actions().is_empty());
    let second_enter = host.event(&ContentEvent::Key {
        key: ControlKey::Enter,
        down: true,
    });
    assert!(second_enter.activated);
    assert_eq!(host.drain_actions()[0].target, DELETE);
}

#[test]
fn content_host_cursor_region_helpers_collect_mounted_visible_regions() {
    let split = SplitViewContent::try_new(SplitViewConstruction {
        config: SplitViewConfig {
            axis: Axis::Horizontal,
            ratio: 0.5,
            divider: 2.0,
            min_pane: 40.0,
            collapsed: None,
        },
        slots: SplitViewSlotIds {
            leading: ComponentId(48302),
            trailing: ComponentId(48303),
            divider: ComponentId(48304),
        },
        leading: Content::new(ComponentId(48305), TextContent::new("Navigation")),
        trailing: Content::new(ComponentId(48306), TextContent::new("Details")),
        budget: 64 * 1024 * 1024,
    })
    .unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(48300),
        StackContent::vertical(
            8.0,
            vec![
                Content::new(ComponentId(48307), LinkContent::new("Docs")),
                Content::new(ComponentId(48301), split),
            ],
        ),
    ))
    .unwrap();
    let mut text = StubText::default();
    render(&mut host, &mut text);
    let resize = host.resize_cursor_regions();
    assert_eq!(resize.len(), 1);
    assert_eq!(resize[0].1, Axis::Horizontal);
    assert!(!resize[0].0.is_empty());

    let hand = host.pointer_hand_cursor_regions();
    assert_eq!(hand.len(), 1);
    assert!(!hand[0].is_empty());

    host.set_window_active(false);
    assert!(host.resize_cursor_regions().is_empty());
    assert!(host.pointer_hand_cursor_regions().is_empty());
}
