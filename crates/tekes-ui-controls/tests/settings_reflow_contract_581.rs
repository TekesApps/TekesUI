//! Contract and regression tests for TekesUI #581 Controls primitives:
//! `min_inline_width`, `FlowRowContent`, `FieldActionRowContent`,
//! `SwitchContent::with_intrinsic_width`, `RadioGroupContent::with_content_alignment`,
//! `GroupedFormRowContent` adaptive reflow, `DisclosureContent::with_settings_section_header_layout`,
//! and `ActionBannerContent`.
use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ButtonVariant, ControlKey,
    composition::{
        ActionBannerContent, Button, Component, ComponentId, Content, ContentEvent, ContentHost,
        ContentRole, DisclosureContent, FieldActionRowContent, FlowRowAlignment, FlowRowContent,
        GroupedFormRowContent, IconImage, IconRenderError, RadioGroupContent, SelectContent,
        StackContent, SwitchContent, TextContent, TextFieldContent, WithIconRenderer,
    },
    extended::{Axis, NoticeTone, Stack},
    layout::LayoutDirection,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Primitive, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Spacing, Theme, proposal};

#[derive(Default)]
struct ProbeText {
    rtl: bool,
    draws: Vec<(String, Rect)>,
}

impl ButtonTextRenderer for ProbeText {
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        Some(self)
    }
    fn layout_direction(&self) -> LayoutDirection {
        if self.rtl {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    }

    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        let natural = value.chars().count() as f32 * 7.0;
        let max_w = if width.is_finite() {
            width.max(1.0)
        } else {
            f32::MAX
        };
        let lines = if max_w < f32::MAX && natural > max_w {
            (natural / max_w).ceil().max(1.0)
        } else {
            1.0
        };
        Size::new(natural.min(max_w), lines * role.style().line_height)
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        rect: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.draws.push((text.to_owned(), rect));
    }
}

impl tekes_ui_controls::TextSurfaceTextRenderer for ProbeText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        _: &tekes_ui_text::Paragraph,
        _: tekes_ui_scene::Point,
        _: Rgba,
        _: Rect,
    ) {
    }
}

impl tekes_ui_controls::TextSurfaceHost for ProbeText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _: Option<f32>,
    ) -> Rc<tekes_ui_text::Paragraph> {
        let len = text.encode_utf16().count();
        let h = f64::from(role.style().line_height);
        Rc::new(tekes_ui_text::Paragraph {
            lines: vec![tekes_ui_text::Line {
                index: 0,
                utf16: 0..len,
                bytes: 0..text.len(),
                ascent: h * 0.8,
                descent: h * 0.2,
                leading: 0.0,
                height: h,
                top: 0.0,
                baseline_y: h * 0.8,
                width: len as f64 * 7.0,
                width_trimmed: len as f64 * 7.0,
                runs: vec![],
                carets: (0..=len).map(|i| (i, i as f64 * 7.0)).collect(),
                graphemes: vec![],
                has_newline: false,
            }],
            height: h,
            width: len as f64 * 7.0,
            default_line_height: h,
            fonts: vec![],
            utf16_len: len,
        })
    }
}

struct StubIcons(Vec<(String, Rect)>);
impl IconRenderer for StubIcons {
    fn prepare_icon(
        &mut self,
        name: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        self.0.push((name.to_owned(), Rect::default()));
        Ok(IconImage::new(ImageId(self.0.len() as u32), Rc::new(())))
    }
    fn draw_icon(&mut self, _: &mut Scene, name: &str, rect: Rect, _: Rgba) {
        self.0.push((name.to_owned(), rect));
    }
}

#[test]
fn switch_intrinsic_width_and_toggle_actions_never_overflow_narrow_rows() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::LIGHT);

    let full = SwitchContent::new("Enabled", true)
        .measure(&mut text, Size::new(500.0, 100.0))
        .size;
    let compact = SwitchContent::new("Enabled", true)
        .with_intrinsic_width(true)
        .measure(&mut text, Size::new(500.0, 100.0))
        .size;
    assert_eq!(full.width, 500.0, "default labeled switch remains full-row");
    assert!(
        compact.width < 200.0,
        "intrinsic switch hugs label + track: {compact:?}"
    );

    let row = GroupedFormRowContent::new(
        "Tekes Local",
        Content::new(ComponentId(10), TextContent::new("Tekes Local")),
        Content::new(
            ComponentId(11),
            FlowRowContent::new(vec![
                Content::new(
                    ComponentId(12),
                    SwitchContent::new("Enabled", true).with_intrinsic_width(true),
                ),
                Content::new(
                    ComponentId(13),
                    Button::new("Default").with_variant(ButtonVariant::Secondary),
                ),
                Content::new(
                    ComponentId(14),
                    Button::new("Restart connection").with_variant(ButtonVariant::Secondary),
                ),
                Content::new(
                    ComponentId(15),
                    Button::new("Delete").with_variant(ButtonVariant::Destructive),
                ),
            ])
            .with_alignment(FlowRowAlignment::Trailing),
        ),
    );
    let mut host = ContentHost::with_actions(Content::new(ComponentId(1), row)).unwrap();
    for width in [770.0, 560.0, 496.0, 340.0] {
        let viewport = Rect::new(0.0, 0.0, width, 600.0);
        host.render(&mut Scene::new(), &mut text, viewport, viewport, palette)
            .unwrap();
        let row_frame = host.get(ComponentId(1)).unwrap().frame();
        for id in [12, 13, 14, 15] {
            let f = host.get(ComponentId(id)).unwrap().frame();
            assert!(
                f.min_x() >= row_frame.min_x() - 0.5 && f.max_x() <= row_frame.max_x() + 0.5,
                "width={width} id={id} rect={f:?} escaped row={row_frame:?}"
            );
        }
        // Verify no pairwise overlap between visible controls in the action group.
        let rects: Vec<Rect> = [12, 13, 14, 15]
            .into_iter()
            .map(|id| host.get(ComponentId(id)).unwrap().frame())
            .collect();
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert!(
                    rects[i]
                        .intersection(&rects[j])
                        .is_none_or(|r| r.is_empty()),
                    "width={width} overlap between {i} ({:?}) and {j} ({:?})",
                    rects[i],
                    rects[j]
                );
            }
        }
    }
    // Click Delete button at ultra-narrow width and confirm action delivers.
    let del_pt = host.get(ComponentId(15)).unwrap().frame().center();
    host.event_with_text(&ContentEvent::PointerDown(del_pt), &mut text)
        .unwrap();
    host.event_with_text(&ContentEvent::PointerUp(del_pt), &mut text)
        .unwrap();
    assert!(
        host.drain_action_records()
            .iter()
            .any(|r| r.action.target == ComponentId(15))
    );
}

#[test]
fn field_action_row_transitions_inline_to_wrapped_and_preserves_field_width() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::DARK);

    let field_content = {
        let mut f = TextFieldContent::new("Executable path", "/opt/homebrew/bin/pi");
        f.show_metadata = false;
        f
    };
    let field_row = FieldActionRowContent::new(
        Content::new(ComponentId(21), field_content),
        vec![
            Content::new(ComponentId(22), Button::new("Choose directory…")),
            Content::new(ComponentId(23), Button::new("Revert path")),
        ],
    )
    .with_leading(Content::new(
        ComponentId(20),
        Button::new("#").with_variant(ButtonVariant::Secondary),
    ));

    let row = GroupedFormRowContent::new(
        "Executable path",
        Content::new(ComponentId(10), TextContent::new("Executable path")),
        Content::new(ComponentId(19), field_row),
    );
    let mut host = ContentHost::with_actions(Content::new(ComponentId(1), row)).unwrap();

    // Wide: field and actions stay inline on one line.
    let wide = Rect::new(0.0, 0.0, 900.0, 400.0);
    host.render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    let f_wide = host.get(ComponentId(21)).unwrap().frame();
    let b1_wide = host.get(ComponentId(22)).unwrap().frame();
    assert!(
        (f_wide.center().y - b1_wide.center().y).abs() < 2.0,
        "f_wide={f_wide:?} b1_wide={b1_wide:?} b2={:?} field_row={:?} row={:?}",
        host.get(ComponentId(23)).unwrap().frame(),
        host.get(ComponentId(19)).unwrap().frame(),
        host.get(ComponentId(1)).unwrap().frame()
    );
    assert!(f_wide.size.width >= 180.0);

    // Also verify 770pt body width keeps every control inside bounds with zero overlap.
    let body = Rect::new(0.0, 0.0, 770.0, 400.0);
    host.render(&mut Scene::new(), &mut text, body, body, palette)
        .unwrap();
    let f_770 = host.get(ComponentId(21)).unwrap().frame();
    let b1_770 = host.get(ComponentId(22)).unwrap().frame();
    let b2_770 = host.get(ComponentId(23)).unwrap().frame();
    assert!((f_770.center().y - b1_770.center().y).abs() < 0.5);
    assert!(f_770.size.width >= 180.0);
    for r in [f_770, b1_770, b2_770] {
        assert!(r.min_x() >= body.min_x() - 0.5 && r.max_x() <= body.max_x() + 0.5);
    }

    // Narrow: row stacks field full width, actions wrap below without overflow.
    for width in [496.0, 340.0] {
        let vp = Rect::new(0.0, 0.0, width, 400.0);
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let outer = host.get(ComponentId(1)).unwrap().frame();
        let f_rect = host.get(ComponentId(21)).unwrap().frame();
        let b1 = host.get(ComponentId(22)).unwrap().frame();
        let b2 = host.get(ComponentId(23)).unwrap().frame();
        assert!(b1.min_y() >= f_rect.max_y() - 0.5);
        for r in [f_rect, b1, b2] {
            assert!(r.min_x() >= outer.min_x() - 0.5 && r.max_x() <= outer.max_x() + 0.5);
        }
        assert!(b1.intersection(&b2).is_none_or(|r| r.is_empty()));
    }
}

#[test]
fn radio_group_end_alignment_keeps_shared_leading_column_and_horizontal_fallback() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::LIGHT);

    let mut radio = RadioGroupContent::new(
        "Target",
        vec!["Short".into(), "Much longer target option".into()],
    )
    .with_content_alignment(proposal::layout::MainAxisDistribution::End);
    radio.set_axis(Axis::Vertical);
    let mut host = ContentHost::with_actions(Content::new(ComponentId(1), radio)).unwrap();
    let vp = Rect::new(0.0, 0.0, 360.0, 200.0);
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let r = host
        .get(ComponentId(1))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap();
    let rows = &r.view().layout().rows;
    assert_eq!(rows.len(), 2);
    assert!(
        (rows[0].frame().min_x() - rows[1].frame().min_x()).abs() < 0.01,
        "vertical options share one leading X"
    );
    assert!(
        (rows[0].frame().max_x() - vp.max_x()).abs() < 0.5,
        "trailing edge aligns to container end: {:?} vs {vp:?}",
        rows[0].frame()
    );
    assert!(
        rows[0].frame().min_x() > vp.min_x() + 100.0,
        "block sits flush right rather than sticking to the left"
    );
}

#[test]
fn settings_section_header_disclosure_aligns_flush_and_places_chevron_after_title() {
    let mut text = ProbeText::default();
    let mut icons = StubIcons(Vec::new());
    let mut renderer = WithIconRenderer::new(&mut text, &mut icons);
    let palette = Palette::from(Theme::LIGHT);

    let peer_heading = Content::new(ComponentId(10), TextContent::heading("General"));
    let disc = Content::new(
        ComponentId(20),
        DisclosureContent::new(
            ComponentId(21),
            Content::new(ComponentId(22), TextContent::heading("Advanced")),
            Content::new(ComponentId(23), TextContent::new("Hidden row")),
            false,
        )
        .with_settings_section_header_layout(),
    );
    let stack = StackContent::panel_sections(ComponentId(1), vec![peer_heading, disc]);
    let mut host = ContentHost::with_actions(stack).unwrap();
    let vp = Rect::new(0.0, 0.0, 480.0, 300.0);
    let mut scene = Scene::new();
    host.render(&mut scene, &mut renderer, vp, vp, palette)
        .unwrap();

    let peer_x = host.get(ComponentId(10)).unwrap().frame().min_x();
    let title_rect = host.get(ComponentId(22)).unwrap().frame();
    assert!(
        (title_rect.min_x() - peer_x).abs() < 0.01,
        "disclosure title left edge ({}) must match peer section heading ({peer_x})",
        title_rect.min_x()
    );
    // An always-visible forward chevron image quad must be emitted right after the title text.
    let img_quad = scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Image(q) => Some(q.rect),
            _ => None,
        })
        .expect("settings disclosure paints chevron image quad even while collapsed");
    let natural_title_w = "Advanced".chars().count() as f32 * 7.0;
    assert!(
        img_quad.min_x() > title_rect.min_x() + natural_title_w,
        "chevron ({img_quad:?}) must sit after title text end ({})",
        title_rect.min_x() + natural_title_w
    );
    assert!(
        img_quad.min_x() < title_rect.min_x() + natural_title_w + 16.0,
        "chevron ({img_quad:?}) must sit snug beside title text, not pinned to far edge"
    );
    let trigger_sem = host
        .semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(21))
        .unwrap();
    assert_eq!(trigger_sem.semantics.role, ContentRole::Button);
    assert_eq!(trigger_sem.semantics.expanded, Some(false));

    // Headless render without an icon renderer also succeeds without error.
    let mut text_only = ProbeText::default();
    host.render(&mut Scene::new(), &mut text_only, vp, vp, palette)
        .unwrap();
}

#[test]
fn action_banner_keeps_paragraph_spacing_single_surface_and_wraps_actions() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::DARK);

    let banner = ActionBannerContent::new(
        "Unsaved changes",
        NoticeTone::Warning,
        "You have unsaved changes on this page.",
        vec![
            Content::new(
                ComponentId(11),
                Button::new("Save changes").with_variant(ButtonVariant::Primary),
            ),
            Content::new(
                ComponentId(12),
                Button::new("Discard draft").with_variant(ButtonVariant::Secondary),
            ),
        ],
    )
    .unwrap()
    .with_title(Some("Unsaved changes".into()))
    .with_detail(Some("Saving updates this provider only.".into()))
    .with_dismiss(ComponentId(13), "Dismiss");

    let mut host = ContentHost::with_actions(Content::new(ComponentId(1), banner)).unwrap();
    let vp = Rect::new(0.0, 0.0, 320.0, 400.0);
    let mut scene = Scene::new();
    host.render(&mut scene, &mut text, vp, vp, palette).unwrap();
    let outer = host.get(ComponentId(1)).unwrap().frame();
    let save_rect = host.get(ComponentId(11)).unwrap().frame();
    let discard_rect = host.get(ComponentId(12)).unwrap().frame();
    let dismiss_rect = host.get(ComponentId(13)).unwrap().frame();

    // Paragraph text draws end at least `Spacing::Relaxed` (12pt) above the first action row.
    let max_text_bottom = text
        .draws
        .iter()
        .filter(|(s, _)| s.contains("unsaved") || s.contains("Saving updates"))
        .map(|(_, r)| r.max_y())
        .fold(0.0_f32, f32::max);
    assert!(
        save_rect.min_y() - max_text_bottom >= Spacing::Relaxed.value() - 0.5,
        "expected >=12pt gap between notice text bottom ({max_text_bottom}) and actions ({save_rect:?})"
    );
    for r in [save_rect, discard_rect, dismiss_rect] {
        assert!(r.min_x() >= outer.min_x() - 0.5 && r.max_x() <= outer.max_x() + 0.5);
    }
    assert!(
        save_rect
            .intersection(&discard_rect)
            .is_none_or(|r| r.is_empty())
    );

    // Verify clicking Save triggers action once.
    let pt = save_rect.center();
    host.event_with_text(&ContentEvent::PointerDown(pt), &mut text)
        .unwrap();
    host.event_with_text(&ContentEvent::PointerUp(pt), &mut text)
        .unwrap();
    assert!(
        host.drain_action_records()
            .iter()
            .any(|r| r.action.target == ComponentId(11))
    );
}

#[test]
fn radio_adaptive_axis_switches_cleanly_and_explicit_set_axis_overrides() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::LIGHT);

    let radio = RadioGroupContent::new(
        "Protocol",
        vec!["OpenAI Responses".into(), "Anthropic Messages".into()],
    )
    .with_content_alignment(proposal::layout::MainAxisDistribution::End)
    .with_adaptive_axis(true);
    let mut host = ContentHost::with_actions(Content::new(ComponentId(1), radio)).unwrap();

    // Wide: lays out horizontally flush right.
    let wide = Rect::new(0.0, 0.0, 420.0, 120.0);
    host.render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    let parts_wide = host
        .get(ComponentId(1))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap()
        .view()
        .layout()
        .rows
        .clone();
    assert_eq!(parts_wide.len(), 2);
    assert!((parts_wide[0].frame().min_y() - parts_wide[1].frame().min_y()).abs() < 0.5);
    assert!((parts_wide[1].frame().max_x() - wide.max_x()).abs() < 0.5);
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<RadioGroupContent>()
            .unwrap()
            .view()
            .effective_axis(),
        Axis::Horizontal
    );

    // Narrow: switches adaptively to vertical flush right with one leading X.
    let narrow = Rect::new(0.0, 0.0, 220.0, 160.0);
    host.render(&mut Scene::new(), &mut text, narrow, narrow, palette)
        .unwrap();
    let parts_narrow = host
        .get(ComponentId(1))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap()
        .view()
        .layout()
        .rows
        .clone();
    assert!(parts_narrow[1].frame().min_y() > parts_narrow[0].frame().max_y() - 0.5);
    assert!((parts_narrow[0].frame().min_x() - parts_narrow[1].frame().min_x()).abs() < 0.5);
    assert!((parts_narrow[0].frame().max_x() - narrow.max_x()).abs() < 0.5);
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<RadioGroupContent>()
            .unwrap()
            .view()
            .effective_axis(),
        Axis::Vertical
    );

    // Explicit `set_axis` disables adaptive mode and restores exact caller control.
    host.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<RadioGroupContent>()
        .unwrap()
        .set_axis(Axis::Vertical);
    assert!(
        !host
            .get(ComponentId(1))
            .unwrap()
            .component::<RadioGroupContent>()
            .unwrap()
            .adaptive_axis()
    );
    host.render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    let parts_explicit = host
        .get(ComponentId(1))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap()
        .view()
        .layout()
        .rows
        .clone();
    assert!(
        parts_explicit[1].frame().min_y() > parts_explicit[0].frame().max_y() - 0.5,
        "explicit Axis::Vertical must remain vertical even on wide layouts"
    );
}

#[test]
fn flow_row_trailing_aligns_flush_right_in_vertical_stack_and_field_clears_inline_cap() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::DARK);

    // Bug 1: standalone trailing FlowRowContent inside a vertical StackContent must
    // fill the available width so Trailing buttons align flush right, not flush left.
    let footer_actions = Content::new(
        ComponentId(10),
        FlowRowContent::new(vec![
            Content::new(ComponentId(11), Button::new("Save server directory")),
            Content::new(ComponentId(12), Button::new("Reset")),
        ])
        .with_alignment(FlowRowAlignment::Trailing),
    );
    let root = Content::new(
        ComponentId(1),
        StackContent::vertical(
            Spacing::Regular.value(),
            vec![
                Content::new(ComponentId(2), TextContent::new("Caption")),
                footer_actions,
            ],
        ),
    );
    let mut host = ContentHost::with_actions(root).unwrap();
    let vp = Rect::new(0.0, 0.0, 520.0, 240.0);
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let flow_rect = host.get(ComponentId(10)).unwrap().frame();
    let reset_rect = host.get(ComponentId(12)).unwrap().frame();
    assert!(
        (flow_rect.max_x() - vp.max_x()).abs() < 0.5,
        "FlowRowContent ({flow_rect:?}) must expand to full stack width ({vp:?})"
    );
    assert!(
        (reset_rect.max_x() - vp.max_x()).abs() < 0.5,
        "Trailing button ({reset_rect:?}) must sit flush right against {vp:?}"
    );

    // `with_fill_width(false)` inside a horizontal StackContent preserves flexible heading space.
    let mut bar = StackContent::horizontal(
        Spacing::Regular.value(),
        vec![
            Content::new(ComponentId(21), TextContent::heading("Section title")),
            Content::new(
                ComponentId(22),
                FlowRowContent::new(vec![Content::new(ComponentId(23), Button::new("Add"))])
                    .with_alignment(FlowRowAlignment::Trailing)
                    .with_fill_width(false),
            ),
        ],
    );
    bar.set_flexible_child(Some(ComponentId(21)));
    let mut bar_host = ContentHost::with_actions(bar.into_content_with_distribution(
        ComponentId(20),
        proposal::layout::MainAxisDistribution::SpaceBetween,
    ))
    .unwrap();
    bar_host
        .render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let heading_rect = bar_host.get(ComponentId(21)).unwrap().frame();
    let add_rect = bar_host.get(ComponentId(23)).unwrap().frame();
    assert!(
        heading_rect.size.width >= 90.0 && add_rect.min_x() - heading_rect.max_x() > 300.0,
        "heading starved or button not trailing: heading={heading_rect:?} add={add_rect:?}"
    );
    assert!((add_rect.max_x() - vp.max_x()).abs() < 0.5);

    // Bug 2: TextFieldContent::inline(..., 25.) inside FieldActionRowContent must keep
    // inline layout when wide and fill the ENTIRE row width (no blank gap) when wrapped.
    let row = FieldActionRowContent::new(
        Content::new(
            ComponentId(31),
            TextFieldContent::inline("Server directory", "/opt/tekes", 25.0),
        ),
        vec![
            Content::new(ComponentId(32), Button::new("Choose directory…")),
            Content::new(ComponentId(33), Button::new("Clear override")),
        ],
    );
    let mut row_host = ContentHost::with_actions(Content::new(ComponentId(30), row)).unwrap();

    // Wide: field + actions stay inline on one row.
    let wide = Rect::new(0.0, 0.0, 720.0, 120.0);
    row_host
        .render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    let f_wide = row_host.get(ComponentId(31)).unwrap().frame();
    let b1_wide = row_host.get(ComponentId(32)).unwrap().frame();
    let b2_wide = row_host.get(ComponentId(33)).unwrap().frame();
    assert!((f_wide.center().y - b1_wide.center().y).abs() < 0.5);
    assert!((b1_wide.min_x() - f_wide.max_x() - Spacing::Regular.value()).abs() < 0.5);
    assert!((b2_wide.max_x() - wide.max_x()).abs() < 0.5);
    assert!(
        f_wide.size.width > 325.0,
        "wide inline field should grow beyond 25em cap to eliminate gap: {f_wide:?}"
    );

    // Narrow: wrapped onto 2 lines; field spans full width, buttons stay flush right below.
    let narrow = Rect::new(0.0, 0.0, 440.0, 160.0);
    row_host
        .render(&mut Scene::new(), &mut text, narrow, narrow, palette)
        .unwrap();
    let f_narrow = row_host.get(ComponentId(31)).unwrap().frame();
    let b2_narrow = row_host.get(ComponentId(33)).unwrap().frame();
    assert!(b2_narrow.min_y() > f_narrow.max_y() - 0.5);
    assert!(
        (f_narrow.max_x() - narrow.max_x()).abs() < 0.5,
        "wrapped field ({f_narrow:?}) must fill full width ({narrow:?}) with zero blank gap"
    );
    assert!(
        (b2_narrow.max_x() - narrow.max_x()).abs() < 0.5,
        "wrapped buttons ({b2_narrow:?}) must remain flush right ({narrow:?})"
    );
}

#[derive(Default)]
struct BaselineProbeText {
    rtl: bool,
    draws: Vec<(String, Rect)>,
}

impl ButtonTextRenderer for BaselineProbeText {
    fn layout_direction(&self) -> LayoutDirection {
        if self.rtl {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    }

    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        let natural = value.chars().count() as f32 * 7.0;
        let max_w = if width.is_finite() {
            width.max(1.0)
        } else {
            f32::MAX
        };
        let lines = if max_w < f32::MAX && natural > max_w {
            (natural / max_w).ceil().max(1.0)
        } else {
            1.0
        };
        Size::new(natural.min(max_w), lines * role.style().line_height)
    }

    fn first_baseline(&mut self, _: &str, role: proposal::TextRole, _: f32) -> Option<f32> {
        Some(role.style().line_height * 0.8)
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        rect: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.draws.push((text.to_owned(), rect));
    }
}

#[test]
fn text_content_collapse_when_blank_preserves_ordinary_and_collapses_opt_in_geometry_and_ax() {
    let mut text = BaselineProbeText::default();
    let palette = Palette::from(Theme::LIGHT);
    let caption_h = proposal::TextRole::UiCaption.style().line_height;
    let body_h = proposal::TextRole::UiBody.style().line_height;

    // Ordinary TextContent keeps existing non-zero blank height, baseline, and AX node.
    for (id, node, expected_h) in [
        (ComponentId(1), TextContent::new(""), body_h),
        (ComponentId(2), TextContent::caption(""), caption_h),
        (ComponentId(3), TextContent::caption("   \t\n "), caption_h),
    ] {
        assert!(!node.collapse_when_blank());
        assert!(!node.semantic_hidden());
        let mut content = Content::new(id, node);
        let m = content.measure(&mut text, Size::new(240.0, 200.0));
        let mi = content.measure_intrinsic(&mut text, Size::new(240.0, 200.0));
        assert!((m.size.height - expected_h).abs() < 0.01);
        assert!((mi.size.height - expected_h).abs() < 0.01);
        assert!(m.first_baseline.is_some());
        assert!(mi.first_baseline.is_some());
        let host = ContentHost::new(content).unwrap();
        assert!(host.semantics().iter().any(|n| n.id == id));
    }

    // Opt-in blank collapsing zeroes geometry/baseline, skips paint, and hides AX.
    let target_id = ComponentId(10);
    let mut host = ContentHost::new(Content::new(
        target_id,
        TextContent::caption("").with_collapse_when_blank(true),
    ))
    .unwrap();
    let initial_mount = host.get(target_id).unwrap().mount_identity();
    let vp = Rect::new(0.0, 0.0, 140.0, 200.0);

    for blank in ["", "   ", "\t\n\r ", "\u{3000}"] {
        host.get_mut(target_id)
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(blank);
        let m = host.get_mut(target_id).unwrap().measure(&mut text, vp.size);
        let mi = host
            .get_mut(target_id)
            .unwrap()
            .measure_intrinsic(&mut text, vp.size);
        assert_eq!(m.size, Size::default(), "blank={blank:?}");
        assert_eq!(mi.size, Size::default(), "blank={blank:?}");
        assert_eq!(m.first_baseline, None, "blank={blank:?}");
        assert_eq!(mi.first_baseline, None, "blank={blank:?}");
        assert!(
            host.get(target_id)
                .unwrap()
                .component::<TextContent>()
                .unwrap()
                .semantic_hidden()
        );
        text.draws.clear();
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        assert!(text.draws.is_empty(), "collapsed text must not draw");
        assert!(
            !host.semantics().iter().any(|n| n.id == target_id),
            "collapsed text must not emit AX ghost for {blank:?}"
        );
    }

    // Transition empty -> single-line -> long multiline wrap -> whitespace -> empty.
    host.get_mut(target_id)
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_text("Short hint");
    let m_short = host.get_mut(target_id).unwrap().measure(&mut text, vp.size);
    assert!((m_short.size.height - caption_h).abs() < 0.01);
    assert!(m_short.first_baseline.is_some());
    assert!(host.semantics().iter().any(|n| n.id == target_id));

    let long =
        "Protocol changes apply only to the selected connection and preserve custom profiles.";
    host.get_mut(target_id)
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_text(long);
    let m_long = host.get_mut(target_id).unwrap().measure(&mut text, vp.size);
    assert!(
        m_long.size.height >= caption_h * 2.0 - 0.01,
        "long text must wrap cleanly: {m_long:?}"
    );
    assert!(m_long.first_baseline.is_some());
    text.draws.clear();
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert_eq!(text.draws.len(), 1);
    assert_eq!(host.get(target_id).unwrap().mount_identity(), initial_mount);
    assert!(host.semantics().iter().any(|n| n.id == target_id));

    for restore in ["  \t\n ", ""] {
        host.get_mut(target_id)
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(restore);
        text.draws.clear();
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        assert_eq!(host.get(target_id).unwrap().mount_identity(), initial_mount);
        let m_restored = host.get_mut(target_id).unwrap().measure(&mut text, vp.size);
        assert_eq!(m_restored.size, Size::default());
        assert_eq!(m_restored.first_baseline, None);
        assert!(text.draws.is_empty());
        assert!(!host.semantics().iter().any(|n| n.id == target_id));
    }

    // Disabling opt-in restores ordinary TextContent behavior.
    host.get_mut(target_id)
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_collapse_when_blank(false);
    let m_ord = host.get_mut(target_id).unwrap().measure(&mut text, vp.size);
    assert!((m_ord.size.height - caption_h).abs() < 0.01);
    assert!(m_ord.first_baseline.is_some());
    assert!(host.semantics().iter().any(|n| n.id == target_id));
}

#[test]
fn stack_collapsed_text_first_middle_last_vertical_and_horizontal_omits_gap_and_preserves_baseline()
{
    let gap = Spacing::Regular.value();
    let palette = Palette::from(Theme::LIGHT);
    let heading_role = proposal::TextRole::UiHeading;
    let caption_role = proposal::TextRole::UiCaption;
    let mut text = BaselineProbeText::default();
    let a_size = text.measure("Alpha", heading_role, 500.0);
    let b_size = text.measure("Beta", caption_role, 500.0);
    let a_base = heading_role.style().line_height * 0.8;
    let b_base = caption_role.style().line_height * 0.8;
    let vp = Rect::new(0.0, 0.0, 260.0, 400.0);

    // Vertical stack: collapsed caption at first, middle, and last.
    for pos in 0..3 {
        let mut children = vec![
            Content::new(ComponentId(1), TextContent::heading("Alpha")),
            Content::new(ComponentId(2), TextContent::caption("Beta")),
        ];
        children.insert(
            pos,
            Content::new(
                ComponentId(3),
                TextContent::caption("").with_collapse_when_blank(true),
            ),
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(10),
            StackContent::vertical(gap, children),
        ))
        .unwrap();
        let m = host
            .get_mut(ComponentId(10))
            .unwrap()
            .measure(&mut text, vp.size);
        let mi = host
            .get_mut(ComponentId(10))
            .unwrap()
            .measure_intrinsic(&mut text, vp.size);
        let expected_h = a_size.height + gap + b_size.height;
        assert!(
            (m.size.height - expected_h).abs() < 0.01,
            "pos={pos} m={m:?}"
        );
        assert!(
            (mi.size.height - expected_h).abs() < 0.01,
            "pos={pos} mi={mi:?}"
        );
        assert_eq!(
            m.first_baseline,
            Some(a_base),
            "pos={pos} baseline must skip collapsed lead"
        );
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let a_rect = host.get(ComponentId(1)).unwrap().frame();
        let b_rect = host.get(ComponentId(2)).unwrap().frame();
        let c_rect = host.get(ComponentId(3)).unwrap().frame();
        assert!((a_rect.min_y() - vp.min_y()).abs() < 0.01, "pos={pos}");
        assert!(
            (b_rect.min_y() - a_rect.max_y() - gap).abs() < 0.01,
            "pos={pos}"
        );
        assert!(c_rect.is_empty(), "pos={pos} c_rect={c_rect:?}");
        assert!(!host.semantics().iter().any(|n| n.id == ComponentId(3)));

        // Populate with long wrapping text, verify expansion with 2 gaps, then clear and restore.
        host.get_mut(ComponentId(3))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text("Expanded optional explanation that wraps onto multiple lines here.");
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let expanded_c = host.get(ComponentId(3)).unwrap().frame();
        assert!(expanded_c.size.height >= caption_role.style().line_height * 2.0 - 0.01);
        assert!(host.semantics().iter().any(|n| n.id == ComponentId(3)));

        host.get_mut(ComponentId(3))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text("   ");
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let restored_a = host.get(ComponentId(1)).unwrap().frame();
        let restored_b = host.get(ComponentId(2)).unwrap().frame();
        assert_eq!(restored_a, a_rect, "pos={pos}");
        assert_eq!(restored_b, b_rect, "pos={pos}");
        assert!(host.get(ComponentId(3)).unwrap().frame().is_empty());
        assert!(!host.semantics().iter().any(|n| n.id == ComponentId(3)));
    }

    // Horizontal stack: collapsed caption at first, middle, and last in both LTR and RTL.
    for rtl in [false, true] {
        text.rtl = rtl;
        for pos in 0..3 {
            let mut children = vec![
                Content::new(ComponentId(1), TextContent::heading("Alpha")),
                Content::new(ComponentId(2), TextContent::caption("Beta")),
            ];
            children.insert(
                pos,
                Content::new(
                    ComponentId(3),
                    TextContent::caption("").with_collapse_when_blank(true),
                ),
            );
            let mut host = ContentHost::new(Content::new(
                ComponentId(10),
                StackContent::horizontal(gap, children),
            ))
            .unwrap();
            let m = host
                .get_mut(ComponentId(10))
                .unwrap()
                .measure(&mut text, vp.size);
            let mi = host
                .get_mut(ComponentId(10))
                .unwrap()
                .measure_intrinsic(&mut text, vp.size);
            let expected_w = a_size.width + gap + b_size.width;
            assert!(
                (m.size.width - expected_w).abs() < 0.01,
                "rtl={rtl} pos={pos} m={m:?}"
            );
            assert!(
                (mi.size.width - expected_w).abs() < 0.01,
                "rtl={rtl} pos={pos} mi={mi:?}"
            );
            assert_eq!(
                m.first_baseline,
                Some(a_base.max(b_base)),
                "rtl={rtl} pos={pos} horizontal baseline must ignore collapsed child"
            );
            host.render(&mut Scene::new(), &mut text, vp, vp, palette)
                .unwrap();
            let a_rect = host.get(ComponentId(1)).unwrap().frame();
            let b_rect = host.get(ComponentId(2)).unwrap().frame();
            assert!(
                ((a_rect.min_y() + a_base) - (b_rect.min_y() + b_base)).abs() < 0.01,
                "rtl={rtl} pos={pos} baselines misaligned: a={a_rect:?} b={b_rect:?}"
            );
            if rtl {
                assert!(
                    (a_rect.min_x() - b_rect.max_x() - gap).abs() < 0.01,
                    "pos={pos}"
                );
            } else {
                assert!(
                    (b_rect.min_x() - a_rect.max_x() - gap).abs() < 0.01,
                    "pos={pos}"
                );
            }
            assert!(host.get(ComponentId(3)).unwrap().frame().is_empty());
        }
    }
    text.rtl = false;

    // Horizontal flexible_child receives full width when its fixed sibling is collapsed.
    let flex_row = StackContent::horizontal(
        gap,
        vec![
            Content::new(
                ComponentId(21),
                TextContent::caption("").with_collapse_when_blank(true),
            ),
            Content::new(ComponentId(22), TextContent::new("Flexible")),
        ],
    )
    .with_flexible_child(ComponentId(22));
    let mut flex_host = ContentHost::new(Content::new(ComponentId(20), flex_row)).unwrap();
    flex_host
        .render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!((flex_host.get(ComponentId(22)).unwrap().frame().min_x() - vp.min_x()).abs() < 0.01);

    // All-collapsed vertical and horizontal stacks produce zero size and no baseline.
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let mut stack = Content::new(
            ComponentId(30),
            StackContent::new(
                Stack { axis, gap },
                vec![
                    Content::new(
                        ComponentId(31),
                        TextContent::caption("").with_collapse_when_blank(true),
                    ),
                    Content::new(
                        ComponentId(32),
                        TextContent::caption("  \t\n").with_collapse_when_blank(true),
                    ),
                ],
            ),
        );
        let m = stack.measure(&mut text, vp.size);
        let mi = stack.measure_intrinsic(&mut text, vp.size);
        assert_eq!(m.size, Size::default(), "axis={axis:?}");
        assert_eq!(mi.size, Size::default(), "axis={axis:?}");
        assert_eq!(m.first_baseline, None, "axis={axis:?}");
        assert_eq!(mi.first_baseline, None, "axis={axis:?}");
    }
}

#[test]
fn grouped_form_row_vertical_stack_with_collapsed_caption_centers_and_handles_long_wrap_and_restore()
 {
    let mut text = BaselineProbeText::default();
    let palette = Palette::from(Theme::LIGHT);
    let caption_h = proposal::TextRole::UiCaption.style().line_height;
    let gap = Spacing::Regular.value();

    let plain_row = GroupedFormRowContent::new(
        "Protocol",
        Content::new(ComponentId(10), TextContent::new("Protocol")),
        Content::new(
            ComponentId(11),
            SelectContent::new("Protocol", vec!["Responses".into(), "Messages".into()]),
        ),
    );
    let stacked_row = GroupedFormRowContent::new(
        "Protocol",
        Content::new(ComponentId(20), TextContent::new("Protocol")),
        Content::new(
            ComponentId(21),
            StackContent::vertical(
                gap,
                vec![
                    Content::new(
                        ComponentId(22),
                        SelectContent::new("Protocol", vec!["Responses".into(), "Messages".into()]),
                    ),
                    Content::new(
                        ComponentId(23),
                        TextContent::caption("").with_collapse_when_blank(true),
                    ),
                ],
            ),
        ),
    );
    let mut plain_host =
        ContentHost::with_actions(Content::new(ComponentId(1), plain_row)).unwrap();
    let mut stacked_host =
        ContentHost::with_actions(Content::new(ComponentId(2), stacked_row)).unwrap();

    // Unchanged (empty and whitespace-only) matches plain Select row height and vertical center.
    let wide = Rect::new(0.0, 0.0, 560.0, 400.0);
    plain_host
        .render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    let plain_h = plain_host.get(ComponentId(1)).unwrap().frame().size.height;
    let baseline_label = plain_host.get(ComponentId(10)).unwrap().frame();
    let baseline_select = plain_host.get(ComponentId(11)).unwrap().frame();
    for blank in ["", "  \n"] {
        stacked_host
            .get_mut(ComponentId(23))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(blank);
        stacked_host
            .render(&mut Scene::new(), &mut text, wide, wide, palette)
            .unwrap();
        let row_f = stacked_host.get(ComponentId(2)).unwrap().frame();
        let label_f = stacked_host.get(ComponentId(20)).unwrap().frame();
        let select_f = stacked_host.get(ComponentId(22)).unwrap().frame();
        let cap_f = stacked_host.get(ComponentId(23)).unwrap().frame();
        assert!(
            (row_f.size.height - plain_h).abs() < 0.01,
            "blank={blank:?} row={row_f:?} plain_h={plain_h}"
        );
        assert!((label_f.center().y - select_f.center().y).abs() < 0.5);
        assert_eq!(label_f, baseline_label);
        assert_eq!(select_f, baseline_select);
        assert!(cap_f.is_empty());
        assert!(
            !stacked_host
                .semantics()
                .iter()
                .any(|n| n.id == ComponentId(23))
        );
    }

    // Modified with long wrapping text across wide and narrow widths.
    let long = "Protocol changes apply only to the selected connection; custom model profiles stay unchanged.";
    stacked_host
        .get_mut(ComponentId(23))
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_text(long);
    for width in [560.0, 320.0, 280.0] {
        let vp = Rect::new(0.0, 0.0, width, 600.0);
        stacked_host
            .render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let row_f = stacked_host.get(ComponentId(2)).unwrap().frame();
        let label_f = stacked_host.get(ComponentId(20)).unwrap().frame();
        let select_f = stacked_host.get(ComponentId(22)).unwrap().frame();
        let cap_f = stacked_host.get(ComponentId(23)).unwrap().frame();
        assert!(
            row_f.size.height > plain_h + caption_h,
            "width={width} row={row_f:?}"
        );
        assert!(
            cap_f.size.height >= caption_h * 2.0 - 0.01,
            "width={width} cap={cap_f:?}"
        );
        assert!(
            (cap_f.min_y() - select_f.max_y() - gap).abs() < 0.5,
            "width={width}"
        );
        assert!(cap_f.min_x() >= row_f.min_x() - 0.5 && cap_f.max_x() <= row_f.max_x() + 0.5);
        assert!(label_f.intersection(&cap_f).is_none_or(|r| r.is_empty()));
        assert!(select_f.intersection(&cap_f).is_none_or(|r| r.is_empty()));
        if !stacked_host
            .get(ComponentId(2))
            .unwrap()
            .component::<GroupedFormRowContent>()
            .unwrap()
            .is_stacked()
        {
            assert!((label_f.center().y - select_f.center().y).abs() < 0.5);
        }
        assert!(
            stacked_host
                .semantics()
                .iter()
                .any(|n| n.id == ComponentId(23))
        );
    }

    // Restored back to blank returns exact original height, frames, and AX absence.
    for restore in ["", "   "] {
        stacked_host
            .get_mut(ComponentId(23))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(restore);
        stacked_host
            .render(&mut Scene::new(), &mut text, wide, wide, palette)
            .unwrap();
        assert!(
            (stacked_host
                .get(ComponentId(2))
                .unwrap()
                .frame()
                .size
                .height
                - plain_h)
                .abs()
                < 0.01
        );
        assert_eq!(
            stacked_host.get(ComponentId(20)).unwrap().frame(),
            baseline_label
        );
        assert_eq!(
            stacked_host.get(ComponentId(22)).unwrap().frame(),
            baseline_select
        );
        assert!(
            stacked_host
                .get(ComponentId(23))
                .unwrap()
                .frame()
                .is_empty()
        );
        assert!(
            !stacked_host
                .semantics()
                .iter()
                .any(|n| n.id == ComponentId(23))
        );
    }

    // ActionBannerContent treats whitespace-only title and detail as absent.
    let mut none_banner = ActionBannerContent::new("Notice", NoticeTone::Info, "Saved.", vec![])
        .unwrap()
        .with_title(None)
        .with_detail(None);
    let mut blank_banner = ActionBannerContent::new("Notice", NoticeTone::Info, "Saved.", vec![])
        .unwrap()
        .with_title(Some("   ".into()))
        .with_detail(Some(" \t ".into()));
    assert_eq!(blank_banner.title(), None);
    assert_eq!(blank_banner.detail(), None);
    let m_none = none_banner.measure(&mut text, Size::new(360.0, 400.0)).size;
    let m_blank = blank_banner
        .measure(&mut text, Size::new(360.0, 400.0))
        .size;
    assert_eq!(m_blank, m_none);
}

#[test]
fn flow_row_preserves_button_press_capture_hover_and_keyboard_across_redraw_frames() {
    let mut text = ProbeText::default();
    let palette = Palette::from(Theme::LIGHT);
    let vp = Rect::new(0.0, 0.0, 420.0, 200.0);
    let root = Content::new(
        ComponentId(1),
        FlowRowContent::new(vec![
            Content::new(
                ComponentId(2),
                TextContent::caption("").with_collapse_when_blank(true),
            ),
            Content::new(ComponentId(3), Button::new("Set dedicated key")),
        ])
        .with_alignment(FlowRowAlignment::Trailing),
    );
    let mut host = ContentHost::with_actions(root).unwrap();
    let quad_fills = |scene: &Scene| -> Vec<Rgba> {
        scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) => Some(q.fill),
                _ => None,
            })
            .collect()
    };

    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(host.get(ComponentId(2)).unwrap().frame().is_empty());
    let btn_frame = host.get(ComponentId(3)).unwrap().frame();
    let center = btn_frame.center();
    let outside = tekes_ui_scene::Point::new(2.0, 2.0);

    // Hover -> PointerDown -> multiple redraw frames -> PointerUp activates once.
    host.event(&ContentEvent::PointerMove(center));
    let mut hover_scene = Scene::new();
    host.render(&mut hover_scene, &mut text, vp, vp, palette)
        .unwrap();
    let hover_fills = quad_fills(&hover_scene);
    assert!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_hovered()
    );

    let down = host.event(&ContentEvent::PointerDown(center));
    assert!(down.consumed && down.capture_pointer);
    assert_eq!(
        host.pointer_capture().map(|(id, _)| id),
        Some(ComponentId(3))
    );
    for _ in 0..2 {
        let mut down_scene = Scene::new();
        host.render(&mut down_scene, &mut text, vp, vp, palette)
            .unwrap();
        let down_fills = quad_fills(&down_scene);
        let btn = host
            .get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap();
        assert!(btn.is_pressed(), "redraw cleared Button pressed state");
        assert!(btn.is_hovered(), "redraw cleared Button hovered state");
        assert!(btn.is_focused(), "redraw cleared Button focus state");
        assert_eq!(
            host.pointer_capture().map(|(id, _)| id),
            Some(ComponentId(3))
        );
        assert_ne!(
            down_fills, hover_fills,
            "pressed frame must differ from hover frame"
        );
        assert!(host.get(ComponentId(2)).unwrap().frame().is_empty());
    }
    let up = host.event(&ContentEvent::PointerUp(center));
    assert!(up.activated);
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );
    assert!(host.pointer_capture().is_none());

    // Drag outside -> redraw -> release outside does not activate.
    host.event(&ContentEvent::PointerDown(center));
    host.event(&ContentEvent::PointerMove(outside));
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert_eq!(
        host.pointer_capture().map(|(id, _)| id),
        Some(ComponentId(3))
    );
    assert!(
        !host
            .get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_pressed()
    );
    assert!(!host.event(&ContentEvent::PointerUp(outside)).activated);
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );
    assert!(host.pointer_capture().is_none());

    // Escape cancel while pressed -> redraw -> release inside does not activate.
    host.event(&ContentEvent::PointerDown(center));
    host.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(
        !host
            .get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_pressed()
    );
    assert!(!host.event(&ContentEvent::PointerUp(center)).activated);
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );

    // Window deactivation while pressed cancels press and capture.
    host.event(&ContentEvent::PointerDown(center));
    host.set_window_active(false);
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(host.pointer_capture().is_none());
    assert!(
        !host
            .get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_pressed()
    );
    host.set_window_active(true);
    assert!(!host.event(&ContentEvent::PointerUp(center)).activated);
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );

    // Disabling while pressed cancels press and capture across redraw.
    host.event(&ContentEvent::PointerDown(center));
    host.get_mut(ComponentId(3))
        .unwrap()
        .component_mut::<Button>()
        .unwrap()
        .set_disabled(true);
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(host.pointer_capture().is_none());
    assert!(
        !host
            .get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_pressed()
    );
    host.get_mut(ComponentId(3))
        .unwrap()
        .component_mut::<Button>()
        .unwrap()
        .set_disabled(false);
    assert!(!host.event(&ContentEvent::PointerUp(center)).activated);
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );

    // Keyboard Space press survives redraw frames and activates on release.
    assert!(host.focus(Some(ComponentId(3)), true));
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Space,
            down: true,
        })
        .consumed
    );
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_pressed()
    );
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Space,
            down: false,
        })
        .activated
    );
    assert_eq!(
        host.get(ComponentId(3))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        2
    );

    // Genuine empty-frame layout cancels active press, focus, and capture.
    host.event(&ContentEvent::PointerDown(center));
    assert_eq!(
        host.pointer_capture().map(|(id, _)| id),
        Some(ComponentId(3))
    );
    let empty = Rect::default();
    host.render(&mut Scene::new(), &mut text, empty, empty, palette)
        .unwrap();
    assert!(host.pointer_capture().is_none());
    let btn = host
        .get(ComponentId(3))
        .unwrap()
        .component::<Button>()
        .unwrap();
    assert!(!btn.is_pressed());
    assert!(!btn.is_focused());
}
