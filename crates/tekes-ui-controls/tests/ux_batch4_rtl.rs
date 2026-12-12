use std::rc::Rc;
use tekes_ui_controls::layout::{
    AlignmentOverride, LayoutDirection, MeasuredChild, layout_measured_children,
    layout_measured_children_with_direction,
};
use tekes_ui_controls::layout_view::IconRenderer;
use tekes_ui_controls::{composition::*, extended::Axis, *};
use tekes_ui_scene::{CornerRadii, Primitive, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct RecordingText {
    direction: LayoutDirection,
    draws: Vec<(String, Rect, ButtonTextAlign)>,
}

impl Default for RecordingText {
    fn default() -> Self {
        Self {
            direction: LayoutDirection::Ltr,
            draws: Vec::new(),
        }
    }
}

impl IconRenderer for RecordingText {
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(tekes_ui_scene::ImageId(42), Rc::new(())))
    }

    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
}

impl ButtonTextRenderer for RecordingText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(self)
    }

    fn measure(&mut self, s: &str, role: proposal::TextRole, width: f32) -> Size {
        Size::new(
            (s.chars().count() as f32 * 8.0).min(width),
            role.style().line_height,
        )
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        label: &str,
        _: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        _: Rgba,
    ) {
        self.draws.push((label.into(), rect, align));
    }

    fn layout_direction(&self) -> LayoutDirection {
        self.direction
    }
}

#[test]
fn layout_measured_children_with_direction_preserves_ltr_and_mirrors_rtl() {
    let bounds = Rect::new(10.0, 20.0, 100.0, 40.0);
    let children = [
        MeasuredChild::new(Size::new(20.0, 10.0)).with_first_baseline(8.0),
        MeasuredChild::new(Size::new(30.0, 14.0)).with_first_baseline(10.0),
    ];

    for axis in [Axis::Horizontal, Axis::Vertical] {
        for policy in [
            proposal::layout::ROW,
            proposal::layout::TEXT_ROW,
            proposal::layout::COLUMN,
        ] {
            let legacy = layout_measured_children(
                bounds,
                axis,
                &children,
                4.0,
                policy,
                AlignmentOverride::default(),
            );
            let ltr = layout_measured_children_with_direction(
                bounds,
                axis,
                &children,
                4.0,
                policy,
                AlignmentOverride::default(),
                LayoutDirection::Ltr,
            );
            assert_eq!(ltr, legacy, "LTR must be bit-identical for {axis:?}");
        }
    }

    let rtl_row = layout_measured_children_with_direction(
        bounds,
        Axis::Horizontal,
        &children,
        4.0,
        proposal::layout::ROW,
        AlignmentOverride::default(),
        LayoutDirection::Rtl,
    );
    // Child 0 (w=20) sits at right edge [90, 110]; child 1 (w=30) sits at [56, 86].
    assert_eq!(rtl_row[0].frame, Rect::new(90.0, 35.0, 20.0, 10.0));
    assert_eq!(rtl_row[1].frame, Rect::new(56.0, 33.0, 30.0, 14.0));
    assert_eq!(rtl_row[0].visible, Some(rtl_row[0].frame));
    assert_eq!(rtl_row[1].visible, Some(rtl_row[1].frame));

    // Vertical RTL mirrors Leading <-> Trailing cross-axis while keeping Center and FirstBaseline.
    let col_leading_rtl = layout_measured_children_with_direction(
        Rect::new(10.0, 20.0, 100.0, 60.0),
        Axis::Vertical,
        &[MeasuredChild::new(Size::new(25.0, 12.0))],
        4.0,
        proposal::layout::COLUMN,
        AlignmentOverride::default(),
        LayoutDirection::Rtl,
    );
    assert_eq!(
        col_leading_rtl[0].frame,
        Rect::new(85.0, 20.0, 25.0, 12.0),
        "vertical Leading cross-axis must align to right edge in RTL"
    );

    let col_trailing_rtl = layout_measured_children_with_direction(
        Rect::new(10.0, 20.0, 100.0, 60.0),
        Axis::Vertical,
        &[MeasuredChild::new(Size::new(25.0, 12.0))],
        4.0,
        proposal::layout::COLUMN,
        AlignmentOverride {
            cross_axis: Some(proposal::layout::CrossAxisAlignment::Trailing),
            ..Default::default()
        },
        LayoutDirection::Rtl,
    );
    assert_eq!(
        col_trailing_rtl[0].frame,
        Rect::new(10.0, 20.0, 25.0, 12.0),
        "vertical Trailing cross-axis must align to left edge in RTL"
    );

    let col_center_rtl = layout_measured_children_with_direction(
        Rect::new(10.0, 20.0, 100.0, 60.0),
        Axis::Vertical,
        &[MeasuredChild::new(Size::new(25.0, 12.0))],
        4.0,
        proposal::layout::COLUMN,
        AlignmentOverride {
            cross_axis: Some(proposal::layout::CrossAxisAlignment::Center),
            ..Default::default()
        },
        LayoutDirection::Rtl,
    );
    assert_eq!(col_center_rtl[0].frame, Rect::new(47.5, 20.0, 25.0, 12.0));

    let col_baseline_rtl = layout_measured_children_with_direction(
        Rect::new(10.0, 20.0, 100.0, 60.0),
        Axis::Vertical,
        &[MeasuredChild::new(Size::new(25.0, 12.0)).with_first_baseline(8.0)],
        4.0,
        proposal::layout::COLUMN,
        AlignmentOverride {
            cross_axis: Some(proposal::layout::CrossAxisAlignment::FirstBaseline),
            ..Default::default()
        },
        LayoutDirection::Rtl,
    );
    assert_eq!(col_baseline_rtl[0].frame, Rect::new(10.0, 20.0, 25.0, 12.0));
}

#[test]
fn host_rtl_mirrors_stack_toolbar_capsule_and_button_icon_and_invalidates_repaint() {
    let nav_group = ToolbarGroup::new(
        ToolbarPlacement::Navigation,
        vec![
            Content::new(ComponentId(11), Button::new("Back")),
            Content::new(ComponentId(12), Button::new("Forward")),
        ],
    );
    let center_group = ToolbarGroup::new(
        ToolbarPlacement::Principal,
        vec![Content::new(ComponentId(21), Button::new("Title"))],
    );
    let capsule_group = ToolbarGroup::new(
        ToolbarPlacement::PrimaryAction,
        vec![
            Content::new(ComponentId(31), Button::new("First").with_selected(true)),
            Content::new(ComponentId(32), Button::new("Middle")),
            Content::new(ComponentId(33), Button::new("Last").with_selected(true)),
        ],
    )
    .with_chrome(ToolbarGroupChrome::Capsule { divided: true });

    let toolbar = ToolbarContent::new(vec![
        Content::new(ComponentId(10), nav_group),
        Content::new(ComponentId(20), center_group),
        Content::new(ComponentId(30), capsule_group),
    ]);

    let stack = StackContent::horizontal(
        8.0,
        vec![
            Content::new(ComponentId(41), Button::new("Alpha")),
            Content::new(ComponentId(42), Button::new("Beta")),
        ],
    );

    let icon_button = Button::icon_label("tekes-new", "Create")
        .unwrap()
        .with_image_position(ButtonImagePosition::Leading);

    let root = Content::new(
        ComponentId(1),
        StackContent::vertical(
            12.0,
            vec![
                Content::new(ComponentId(2), toolbar),
                Content::new(ComponentId(3), stack),
                Content::new(ComponentId(4), icon_button),
            ],
        ),
    );

    let mut host = ContentHost::new(root).unwrap();
    assert_eq!(host.layout_direction(), LayoutDirection::Ltr);

    let frame = Rect::new(0.0, 0.0, 800.0, 300.0);
    let palette: Palette = Theme::LIGHT.into();
    let mut ltr_text = RecordingText::default();
    let mut ltr_scene = Scene::new();
    host.render(&mut ltr_scene, &mut ltr_text, frame, frame, palette)
        .unwrap();

    // Repaint succeeds while direction and state match the rendered snapshot.
    host.repaint_current(&mut Scene::new(), &mut ltr_text, frame, frame, palette)
        .unwrap();

    // Verify LTR baseline positions before flipping to RTL.
    let ltr_stack_a = host.get(ComponentId(41)).unwrap().frame();
    let ltr_stack_b = host.get(ComponentId(42)).unwrap().frame();
    assert!(ltr_stack_a.max_x() <= ltr_stack_b.min_x());

    let ltr_nav = host.get(ComponentId(10)).unwrap().frame();
    let ltr_act = host.get(ComponentId(30)).unwrap().frame();
    assert!(ltr_nav.max_x() < ltr_act.min_x());

    let ltr_label = ltr_text
        .draws
        .iter()
        .find(|(s, _, _)| s == "Create")
        .unwrap()
        .1;
    let ltr_icon = ltr_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Image(quad) => Some(quad.rect),
            _ => None,
        })
        .unwrap();
    assert!(ltr_icon.max_x() <= ltr_label.min_x());

    // Switching to RTL rejects repaint_current until re-rendered.
    assert!(host.set_layout_direction(LayoutDirection::Rtl));
    assert!(!host.set_layout_direction(LayoutDirection::Rtl));
    assert_eq!(host.layout_direction(), LayoutDirection::Rtl);

    let mut stale_text = RecordingText::default();
    let repaint_err = host
        .repaint_current(&mut Scene::new(), &mut stale_text, frame, frame, palette)
        .unwrap_err();
    assert_eq!(
        repaint_err,
        CompositionError::CurveGeometry(tekes_ui_scene::ClipError::StaleShapeKey)
    );

    let mut rtl_text = RecordingText::default();
    let mut rtl_scene = Scene::new();
    host.render(&mut rtl_scene, &mut rtl_text, frame, frame, palette)
        .unwrap();
    host.repaint_current(&mut Scene::new(), &mut rtl_text, frame, frame, palette)
        .unwrap();

    // 1) StackContent mirrors child order horizontally in RTL.
    let rtl_stack_a = host.get(ComponentId(41)).unwrap().frame();
    let rtl_stack_b = host.get(ComponentId(42)).unwrap().frame();
    assert!(
        rtl_stack_a.min_x() > rtl_stack_b.max_x(),
        "StackContent child 0 ({rtl_stack_a:?}) must be right of child 1 ({rtl_stack_b:?}) in RTL"
    );

    // 2) ToolbarContent places Navigation on right and PrimaryAction on left, mirroring items inside sections.
    let rtl_nav = host.get(ComponentId(10)).unwrap().frame();
    let rtl_center = host.get(ComponentId(20)).unwrap().frame();
    let rtl_act = host.get(ComponentId(30)).unwrap().frame();
    assert!(rtl_act.max_x() < rtl_center.min_x());
    assert!(rtl_center.max_x() < rtl_nav.min_x());

    let back_frame = host.get(ComponentId(11)).unwrap().frame();
    let forward_frame = host.get(ComponentId(12)).unwrap().frame();
    assert!(back_frame.min_x() > forward_frame.max_x());

    // 3) ToolbarGroup capsule mirrors segment order and flips outer corner radii.
    let seg_first = host.get(ComponentId(31)).unwrap().frame();
    let seg_mid = host.get(ComponentId(32)).unwrap().frame();
    let seg_last = host.get(ComponentId(33)).unwrap().frame();
    assert!(seg_last.max_x() <= seg_mid.min_x() + 0.01);
    assert!(seg_mid.max_x() <= seg_first.min_x() + 0.01);

    let find_segment_radii = |seg: Rect| -> CornerRadii {
        rtl_scene
            .primitives()
            .iter()
            .find_map(|p| match p {
                Primitive::Quad(q) | Primitive::KeyedQuad { quad: q, .. }
                    if (q.rect.origin.x - seg.origin.x).abs() < 0.01
                        && (q.rect.size.width - seg.size.width).abs() < 0.01
                        && (q.rect.size.height - seg.size.height).abs() < 0.01 =>
                {
                    Some(q.corner_radii)
                }
                _ => None,
            })
            .expect("selected capsule segment should paint a background quad")
    };
    let first_radii = find_segment_radii(seg_first);
    let last_radii = find_segment_radii(seg_last);
    assert_eq!(first_radii.top_left, 0.0);
    assert_eq!(first_radii.bottom_left, 0.0);
    assert!(first_radii.top_right > 0.0);
    assert!(first_radii.bottom_right > 0.0);
    assert!(last_radii.top_left > 0.0);
    assert!(last_radii.bottom_left > 0.0);
    assert_eq!(last_radii.top_right, 0.0);
    assert_eq!(last_radii.bottom_right, 0.0);

    // 4) Button with Leading icon places icon to the right of its label in RTL.
    let rtl_label = rtl_text
        .draws
        .iter()
        .find(|(s, _, _)| s == "Create")
        .unwrap()
        .1;
    let rtl_icon = rtl_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Image(quad) => Some(quad.rect),
            _ => None,
        })
        .unwrap();
    assert!(
        rtl_icon.min_x() >= rtl_label.max_x(),
        "Leading icon ({rtl_icon:?}) must sit right of label ({rtl_label:?}) in RTL"
    );

    // 5) Explicit StackContent::with_layout_direction(Some(Ltr)) overrides host RTL.
    let mut override_host = ContentHost::new(Content::new(
        ComponentId(50),
        StackContent::horizontal(
            8.0,
            vec![
                Content::new(ComponentId(51), Button::new("Left")),
                Content::new(ComponentId(52), Button::new("Right")),
            ],
        )
        .with_layout_direction(Some(LayoutDirection::Ltr)),
    ))
    .unwrap();
    override_host.set_layout_direction(LayoutDirection::Rtl);
    override_host
        .render(
            &mut Scene::new(),
            &mut RecordingText::default(),
            frame,
            frame,
            palette,
        )
        .unwrap();
    let ov_left = override_host.get(ComponentId(51)).unwrap().frame();
    let ov_right = override_host.get(ComponentId(52)).unwrap().frame();
    assert!(ov_left.max_x() <= ov_right.min_x());
}
