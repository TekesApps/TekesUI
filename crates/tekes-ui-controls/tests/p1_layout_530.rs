//! Regression & acceptance tests for Issue #530:
//! 1. `GroupedFormRowContent` block padding raised to 12pt (`space-relaxed`)
//! 2. `StackContent` & `layout_measured_children` collapse gaps for `<= 0.0` slots
//!    while preserving explicit non-zero spacers
//! 3. `place_overlay` / `MenuView` / `PopoverView` / `TooltipView` preserve `>= 8pt`
//!    viewport margin and degrade gracefully on tiny viewports
//! 4. `TextViewport::Grow` vertically centers 0–1 line content and transitions smoothly
//!    to top-aligned multiline without breaking hit-testing or caret geometry

use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, Menu, TextSurfaceHost, TextSurfacePresentation,
    TextSurfaceTextRenderer,
    composition::{
        Component, ComponentId, Content, ContentHost, GroupedFormRowContent, StackContent,
        SwitchContent, TextContent, TextFieldContent, TextViewport,
    },
    extended::{Axis, Popover, Tooltip},
    feedback_view::{MenuView, PopoverPlacement, PopoverView, TooltipView},
    layout::{
        AlignmentOverride, LayoutDirection, MeasuredChild, layout_measured_children,
        layout_measured_children_with_direction,
    },
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{
    Palette, Rgba, Theme,
    proposal::{
        self, TextRole,
        layout::{self, MainAxisDistribution},
    },
};

#[derive(Default)]
struct RecordingText {
    pushed_origins: Vec<(String, Point)>,
}

impl RecordingText {
    fn shape_multiline(text: &str, role: TextRole) -> Rc<Paragraph> {
        let h = f64::from(role.style().line_height);
        let raw_lines: Vec<&str> = if text.is_empty() {
            vec![""]
        } else {
            text.split('\n').collect()
        };
        let mut lines = Vec::with_capacity(raw_lines.len());
        let mut utf16_offset = 0usize;
        let mut byte_offset = 0usize;
        let mut max_w = 0.0_f64;
        for (idx, line_str) in raw_lines.iter().enumerate() {
            let utf16_len = line_str.encode_utf16().count();
            let byte_len = line_str.len();
            let w = utf16_len as f64 * 8.0;
            max_w = max_w.max(w);
            let top = idx as f64 * h;
            let has_newline = idx + 1 < raw_lines.len();
            lines.push(Line {
                index: idx,
                utf16: utf16_offset..(utf16_offset + utf16_len),
                bytes: byte_offset..(byte_offset + byte_len),
                ascent: h * 0.8,
                descent: h * 0.2,
                leading: 0.0,
                height: h,
                top,
                baseline_y: top + h * 0.8,
                width: w,
                width_trimmed: w,
                runs: vec![],
                carets: (0..=utf16_len)
                    .map(|i| (utf16_offset + i, i as f64 * 8.0))
                    .collect(),
                graphemes: vec![],
                has_newline,
            });
            utf16_offset += utf16_len + usize::from(has_newline);
            byte_offset += byte_len + usize::from(has_newline);
        }
        let total_height = lines.len() as f64 * h;
        let total_utf16 = text.encode_utf16().count();
        Rc::new(Paragraph {
            lines,
            height: total_height,
            width: max_w,
            default_line_height: h,
            fonts: vec![],
            utf16_len: total_utf16,
        })
    }
}

impl ButtonTextRenderer for RecordingText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }

    fn measure(&mut self, value: &str, role: TextRole, width: f32) -> Size {
        let natural_w = value.chars().count() as f32 * 8.0;
        let lines = if width.is_finite() && width > 0.0 && natural_w > width {
            (natural_w / width).ceil()
        } else {
            1.0
        };
        Size::new(
            natural_w.min(width.max(0.0)),
            lines * role.style().line_height,
        )
    }

    fn draw(&mut self, _: &mut Scene, _: &str, _: TextRole, _: Rect, _: ButtonTextAlign, _: Rgba) {}
}

impl TextSurfaceTextRenderer for RecordingText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        _: Rgba,
        _: Rect,
    ) {
        self.pushed_origins.push((
            format!("lines={},h={:.1}", paragraph.lines.len(), paragraph.height),
            origin,
        ));
    }
}

impl TextSurfaceHost for RecordingText {
    fn shape_surface(&mut self, text: &str, role: TextRole, _: Option<f32>) -> Rc<Paragraph> {
        Self::shape_multiline(text, role)
    }
}

#[derive(Debug)]
struct FixedBox(Size);

impl Component for FixedBox {
    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
        MeasuredChild::new(self.0)
    }
}

#[derive(Debug)]
struct FlexFillBox {
    last_available: Size,
    cross: f32,
}

impl Component for FlexFillBox {
    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.last_available = available;
        MeasuredChild::new(Size::new(available.width, self.cross))
    }
}

#[test]
fn issue_530_grouped_form_row_block_padding_is_12pt_and_separates_multiline_labels() {
    let block = proposal::metric("spacing", "space-grouped-form-row-block")
        .expect("space-grouped-form-row-block token");
    assert!(
        (10.0..=12.0).contains(&block),
        "expected block padding in 10..=12pt, got {block}"
    );
    assert_eq!(block, 12.0);
    assert_eq!(GroupedFormRowContent::padding(), Size::new(16.0, 12.0));

    let mut text = RecordingText::default();
    let min_content = proposal::metric("size", "c-row-min-height").unwrap();

    // Single-line row height includes 12pt top + 12pt bottom padding around c-row-min-height.
    let mut single = GroupedFormRowContent::new(
        "Single",
        Content::new(ComponentId(1), TextContent::new("Notifications")),
        Content::new(ComponentId(2), SwitchContent::new("", true)),
    )
    .in_group(false, true);
    let single_size = single.measure(&mut text, Size::new(560.0, 400.0)).size;
    assert_eq!(single_size.height, min_content + 24.0);

    // Multi-line label gets >= 12pt breathing room above and below the row divider.
    let mut multiline = GroupedFormRowContent::new(
        "Multiline",
        Content::new(ComponentId(3), FixedBox(Size::new(220.0, 60.0))),
        Content::new(ComponentId(4), SwitchContent::new("", false)),
    )
    .in_group(false, true);
    let multi_size = multiline.measure(&mut text, Size::new(560.0, 400.0)).size;
    assert_eq!(multi_size.height, 60.0 + 24.0);
    let frame = Rect::new(0.0, 100.0, 560.0, multi_size.height);
    multiline.arrange(&mut text, frame, frame);
    let label_frame = multiline.label().frame();
    assert_eq!(label_frame.min_y() - frame.min_y(), 12.0);
    assert_eq!(frame.max_y() - label_frame.max_y(), 12.0);
}

#[test]
fn issue_530_stack_content_and_layout_collapse_zero_size_slots_without_breaking_nonzero_spacers() {
    let mut text = RecordingText::default();

    // Vertical stack with leading, consecutive middle, and trailing 0x0 empty slots.
    let mut vstack = StackContent::vertical(
        12.0,
        vec![
            Content::new(ComponentId(1), FixedBox(Size::new(0.0, 0.0))),
            Content::new(ComponentId(2), FixedBox(Size::new(120.0, 24.0))),
            Content::new(ComponentId(3), FixedBox(Size::new(0.0, 0.0))),
            Content::new(ComponentId(4), FixedBox(Size::new(0.0, 0.0))),
            Content::new(ComponentId(5), FixedBox(Size::new(120.0, 36.0))),
            Content::new(ComponentId(6), FixedBox(Size::new(0.0, 0.0))),
        ],
    );
    let v_measured = vstack.measure(&mut text, Size::new(200.0, 500.0)).size;
    // Only 1 gap (12pt) between the two non-empty items: 24 + 12 + 36 = 72pt (NOT 24 + 5*12 + 36 = 120pt).
    assert_eq!(v_measured.height, 72.0);
    let vframe = Rect::new(10.0, 20.0, 200.0, v_measured.height);
    vstack.arrange(&mut text, vframe, vframe);
    let a = vstack.children()[1].frame();
    let b = vstack.children()[4].frame();
    assert_eq!(a.min_y(), vframe.min_y(), "no leading ghost gap");
    assert_eq!(
        b.min_y() - a.max_y(),
        12.0,
        "single gap between active siblings"
    );
    assert_eq!(b.max_y(), vframe.max_y(), "no trailing ghost gap");

    // Horizontal stack with flexible child: empty 0x0 siblings must not steal gap budget.
    let mut hstack = StackContent::horizontal(
        10.0,
        vec![
            Content::new(ComponentId(10), FixedBox(Size::new(0.0, 0.0))),
            Content::new(
                ComponentId(11),
                FlexFillBox {
                    last_available: Size::default(),
                    cross: 28.0,
                },
            ),
            Content::new(ComponentId(12), FixedBox(Size::new(0.0, 0.0))),
            Content::new(ComponentId(13), FixedBox(Size::new(40.0, 28.0))),
        ],
    )
    .with_flexible_child(ComponentId(11));
    let h_measured = hstack.measure(&mut text, Size::new(200.0, 40.0)).size;
    // Available = 200, fixed = 40, only 1 active fixed sibling => 1 gap (10pt) => flex gets 150pt.
    assert_eq!(h_measured.width, 200.0);
    assert_eq!(
        hstack.children()[1]
            .component::<FlexFillBox>()
            .unwrap()
            .last_available
            .width,
        150.0
    );

    // Explicit non-zero spacer IS preserved (keeps its extent and gaps on both sides).
    let mut with_spacer = StackContent::vertical(
        8.0,
        vec![
            Content::new(ComponentId(20), FixedBox(Size::new(100.0, 20.0))),
            Content::new(ComponentId(21), FixedBox(Size::new(1.0, 16.0))),
            Content::new(ComponentId(22), FixedBox(Size::new(100.0, 20.0))),
        ],
    );
    let spacer_size = with_spacer.measure(&mut text, Size::new(100.0, 400.0)).size;
    assert_eq!(spacer_size.height, 20.0 + 8.0 + 16.0 + 8.0 + 20.0);

    // layout_measured_children in LTR & RTL with Start / Center / End / SpaceBetween.
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        let placed = layout_measured_children_with_direction(
            Rect::new(0.0, 0.0, 120.0, 24.0),
            Axis::Horizontal,
            &[
                MeasuredChild::new(Size::new(0.0, 0.0)),
                MeasuredChild::new(Size::new(20.0, 16.0)),
                MeasuredChild::new(Size::new(0.0, 16.0)),
                MeasuredChild::new(Size::new(30.0, 16.0)),
            ],
            10.0,
            layout::ROW,
            AlignmentOverride::default(),
            direction,
        );
        if direction == LayoutDirection::Ltr {
            assert_eq!(placed[1].frame.min_x(), 0.0);
            assert_eq!(placed[3].frame.min_x(), 30.0);
        } else {
            assert_eq!(placed[1].frame.max_x(), 120.0);
            assert_eq!(placed[3].frame.max_x(), 90.0);
        }
    }

    let centered = layout_measured_children(
        Rect::new(0.0, 0.0, 100.0, 24.0),
        Axis::Horizontal,
        &[
            MeasuredChild::new(Size::new(0.0, 0.0)),
            MeasuredChild::new(Size::new(20.0, 16.0)),
        ],
        12.0,
        layout::ROW,
        AlignmentOverride {
            main_axis: Some(MainAxisDistribution::Center),
            cross_axis: None,
        },
    );
    assert_eq!(centered[1].frame.min_x(), 40.0);
}

#[test]
fn issue_530_place_overlay_and_menu_preserve_viewport_margin_and_handle_tiny_viewports() {
    let mut text = RecordingText::default();
    let palette = Palette::from(Theme::LIGHT);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let margin = proposal::metric("spacing", "space-regular").unwrap();
    assert_eq!(margin, 8.0);

    // Menu anchored flush at all 4 viewport corners must retain >= 8pt safe margin.
    let corner_anchors = [
        Rect::new(0.0, 4.0, 44.0, 28.0),
        Rect::new(756.0, 4.0, 44.0, 28.0),
        Rect::new(0.0, 568.0, 44.0, 28.0),
        Rect::new(756.0, 568.0, 44.0, 28.0),
    ];
    let labels = ["Compact", "Comfortable", "Spacious"];
    for anchor in corner_anchors {
        let mut menu_view = MenuView::new_external();
        let mut model = Menu::new(labels.len());
        model.open = true;
        let layout = menu_view
            .render_with_model(
                &mut model,
                &mut Scene::new(),
                &mut text,
                &labels,
                anchor,
                viewport,
                None,
                palette,
                TextRole::UiBody,
                false,
            )
            .expect("open menu");
        assert!(
            layout.popup.min_x() >= viewport.min_x() + margin,
            "left margin violated for anchor {anchor:?}: {:?}",
            layout.popup
        );
        assert!(
            layout.popup.max_x() <= viewport.max_x() - margin,
            "right margin violated for anchor {anchor:?}: {:?}",
            layout.popup
        );
        assert!(
            layout.popup.min_y() >= viewport.min_y() + margin,
            "top margin violated for anchor {anchor:?}: {:?}",
            layout.popup
        );
        assert!(
            layout.popup.max_y() <= viewport.max_y() - margin,
            "bottom margin violated for anchor {anchor:?}: {:?}",
            layout.popup
        );
    }

    // Tall scrolling menu anchored near top retains >= 8pt bottom margin without overlapping anchor.
    let many: Vec<&str> = (0..30).map(|_| "Menu Item").collect();
    let top_anchor = Rect::new(700.0, 12.0, 80.0, 28.0);
    let mut tall_menu = MenuView::new_external();
    let mut tall_model = Menu::new(many.len());
    tall_model.open = true;
    let tall_layout = tall_menu
        .render_with_model(
            &mut tall_model,
            &mut Scene::new(),
            &mut text,
            &many,
            top_anchor,
            viewport,
            None,
            palette,
            TextRole::UiBody,
            false,
        )
        .expect("tall menu");
    assert!(tall_layout.popup.min_y() >= top_anchor.max_y());
    assert!(tall_layout.popup.max_y() <= viewport.max_y() - margin);
    assert!(tall_layout.popup.max_x() <= viewport.max_x() - margin);

    // PopoverView in Below and RightStart placements respects >= 8pt margin on all sides.
    for placement in [
        PopoverPlacement::Below,
        PopoverPlacement::RightStart,
        PopoverPlacement::RightCenter,
        PopoverPlacement::RightEnd,
    ] {
        let mut popover = PopoverView::default();
        popover.set_placement(placement);
        let model = Popover {
            open: true,
            ..Popover::default()
        };
        let layout = popover.render(
            &mut Scene::new(),
            &mut text,
            &model,
            Rect::new(760.0, 560.0, 32.0, 32.0),
            Size::new(220.0, 140.0),
            viewport,
            None,
            palette,
            TextRole::UiBody,
        );
        assert!(layout.frame.min_x() >= viewport.min_x() + margin);
        assert!(layout.frame.max_x() <= viewport.max_x() - margin);
        assert!(layout.frame.min_y() >= viewport.min_y() + margin);
        assert!(layout.frame.max_y() <= viewport.max_y() - margin);
    }

    // TooltipView at right edge keeps >= 8pt margin.
    let mut tooltip = TooltipView::default();
    let tip_model = Tooltip {
        text: "Settings".into(),
        visible: true,
    };
    let tip_layout = tooltip.render(
        &mut Scene::new(),
        &mut text,
        &tip_model,
        Rect::new(760.0, 8.0, 32.0, 28.0),
        Size::new(140.0, 32.0),
        viewport,
        None,
        palette,
        TextRole::UiBody,
    );
    assert!(tip_layout.frame.max_x() <= viewport.max_x() - margin);

    // Tiny viewport degrades gracefully without collapsing to zero or panicking.
    let tiny = Rect::new(0.0, 0.0, 16.0, 16.0);
    let mut tiny_tip = TooltipView::default();
    let tiny_layout = tiny_tip.render(
        &mut Scene::new(),
        &mut text,
        &tip_model,
        Rect::new(2.0, 2.0, 4.0, 4.0),
        Size::new(100.0, 32.0),
        tiny,
        None,
        palette,
        TextRole::UiBody,
    );
    assert!(tiny_layout.frame.size.width > 0.0 && tiny_layout.frame.size.height > 0.0);
    assert!(tiny_layout.frame.min_x() >= tiny.min_x() && tiny_layout.frame.max_x() <= tiny.max_x());
    assert!(tiny_layout.frame.min_y() >= tiny.min_y() && tiny_layout.frame.max_y() <= tiny.max_y());
}

#[test]
fn issue_530_text_viewport_grow_centers_single_line_and_transitions_to_top_aligned_multiline() {
    let mut text = RecordingText::default();
    let palette = Palette::from(Theme::LIGHT);
    let line_height = TextRole::MultilineBody.style().line_height;

    // 1. Composer-style Grow multiline Content field with min = 28pt (matching adjacent 28x28 buttons).
    let mut composer = TextFieldContent::multiline("Composer", "")
        .with_surface_presentation(TextSurfacePresentation::Content);
    composer.show_metadata = false;
    composer.viewport = TextViewport::Grow {
        min: 28.0,
        max: 140.0,
    };
    composer.set_placeholder(Some("Ask anything…".into()));

    let mut host = ContentHost::new(Content::new(ComponentId(1), composer)).unwrap();
    let area = Rect::new(10.0, 20.0, 320.0, 200.0);

    // Empty (0-line) unfocused state: placeholder & caret vertically centered in 28pt box.
    text.pushed_origins.clear();
    host.render(&mut Scene::new(), &mut text, area, area, palette)
        .unwrap();
    let field = host
        .get(ComponentId(1))
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap();
    let outer = field.surface().outer();
    let inner = field.surface().inner();
    assert_eq!(outer.size.height, 28.0);
    let expected_centered_y = inner.min_y() + (inner.size.height - line_height) * 0.5;
    assert!(
        (field.surface().origin().y - expected_centered_y).abs() <= 0.01,
        "empty Grow editor must vertically center origin: got {} expected {}",
        field.surface().origin().y,
        expected_centered_y
    );
    assert!(
        (field.surface().caret().center().y - outer.center().y).abs() <= 0.01,
        "caret center must align with adjacent 28x28 button center"
    );
    // Placeholder was pushed at the rounded centered Y coordinate (last push_visible call).
    let (_, placeholder_origin) = text.pushed_origins.last().expect("placeholder push");
    assert_eq!(placeholder_origin.y, expected_centered_y.round());

    // 2. Single-line text: vertically centered AND hit-testing uses exact centered geometry.
    host.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .insert_text("Hello", None);
    host.render(&mut Scene::new(), &mut text, area, area, palette)
        .unwrap();
    let surface = host
        .get(ComponentId(1))
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface();
    assert_eq!(surface.outer().size.height, 28.0);
    assert!((surface.origin().y - expected_centered_y).abs() <= 0.01);
    assert_eq!(surface.caret().min_y(), surface.origin().y);
    let hit_point = Point::new(surface.origin().x + 16.0, surface.outer().center().y);
    assert_eq!(surface.hit(hit_point), Some(2));

    // 3. Multi-line text exceeding min (3 lines): grows and transitions smoothly to top-aligned.
    host.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .insert_text("\nSecond line\nThird line", None);
    host.render(&mut Scene::new(), &mut text, area, area, palette)
        .unwrap();
    let surface = host
        .get(ComponentId(1))
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface();
    assert_eq!(surface.outer().size.height, line_height * 3.0);
    assert_eq!(
        surface.origin().y,
        surface.inner().min_y(),
        "multiline Grow editor exceeding min height must be top-aligned"
    );
    // Hit-testing line 0 and line 2 hits distinct UTF-16 ranges accurately.
    let line0_hit = surface.hit(Point::new(
        surface.inner().min_x() + 8.0,
        surface.inner().min_y() + line_height * 0.5,
    ));
    let line2_hit = surface.hit(Point::new(
        surface.inner().min_x() + 8.0,
        surface.inner().min_y() + line_height * 2.5,
    ));
    assert_eq!(line0_hit, Some(1));
    assert!(line2_hit.unwrap() > 16);

    // 4. Control: Fixed multiline textarea stays top-aligned even when empty/single-line.
    let mut fixed = TextFieldContent::multiline("Notes", "One line");
    fixed.show_metadata = false;
    fixed.viewport = TextViewport::Fixed(100.0);
    let mut fixed_host = ContentHost::new(Content::new(ComponentId(2), fixed)).unwrap();
    fixed_host
        .render(&mut Scene::new(), &mut text, area, area, palette)
        .unwrap();
    let fixed_surface = fixed_host
        .get(ComponentId(2))
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface();
    assert_eq!(
        fixed_surface.origin().y,
        fixed_surface.inner().min_y(),
        "Fixed multiline textarea must remain top-aligned"
    );
}
