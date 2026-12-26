use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TextSurfaceHost, TextSurfaceTextRenderer, TickingNumber,
    composition::{
        Button, Component, ComponentId, Content, ContentActionKind, ContentEvent, ContentHost,
        IconImage, IconRenderError, IconTextContent, RichContent, RichDocument, SplitViewConfig,
        SplitViewConstruction, SplitViewContent, SplitViewSlotIds, StackContent, SwitchContent,
        TextContent, WithIconRenderer,
    },
    extended::{Axis, Banner, DiffView, NoticeTone, Popover, Slider, Switch, Toast},
    feedback_view::{BannerView, DialogView, PopoverView, ToastView},
    layout::{AlignmentOverride, MeasuredChild, layout_measured_children},
    layout_view::{IconRenderer, SelectionEvent, SliderView, SwitchView},
};
use tekes_ui_scene::{CornerRadii, ImageId, Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{
    CornerRadius, Palette, Rgba, Theme, metrics::container_breakpoints, proposal,
};

#[derive(Default)]
struct MetricsText {
    tabular_measures: usize,
    tabular_draws: usize,
    drawn: Vec<(String, Rect)>,
    pushed: Vec<(String, Rgba, Rect)>,
}

impl ButtonTextRenderer for MetricsText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let char_w = if role == proposal::TextRole::UiHeading {
            14.0
        } else if role == proposal::TextRole::UiCaption {
            6.0
        } else {
            8.0
        };
        let mut width = 0.0_f32;
        for ch in text.chars() {
            width += if ch == '1' { char_w * 0.5 } else { char_w };
        }
        Size::new(width.min(max_width.max(0.0)), role.style().line_height)
    }
    fn first_line_height(&mut self, _: &str, role: proposal::TextRole, _: f32) -> f32 {
        role.style().line_height
    }
    fn cap_height(&mut self, role: proposal::TextRole) -> Option<f32> {
        Some(role.style().size * 0.72)
    }
    fn first_baseline(&mut self, _: &str, role: proposal::TextRole, _: f32) -> Option<f32> {
        Some(role.style().line_height * 0.78)
    }
    fn measure_tabular(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        self.tabular_measures += 1;
        Size::new(
            (text.chars().count() as f32 * 8.0).min(max_width.max(0.0)),
            role.style().line_height,
        )
    }
    fn draw_tabular(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.tabular_draws += 1;
        self.draw(scene, text, role, rect, align, ink);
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
        self.drawn.push((text.to_owned(), rect));
    }
}

impl TextSurfaceHost for MetricsText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let line_h = f64::from(role.style().line_height);
        let ascent = line_h * 0.78;
        let descent = line_h - ascent;
        let mut lines = Vec::new();
        let mut y = 0.0;
        let mut u16 = 0;
        let mut byte = 0;
        let mut max_w = 0.0_f64;
        for segment in text.split_inclusive('\n') {
            let has_nl = segment.ends_with('\n');
            let len_u16 = segment.encode_utf16().count();
            let mut glyphs = Vec::new();
            let mut carets = Vec::new();
            let mut x = 0.0;
            let mut cur = u16;
            for ch in segment.chars() {
                carets.push((cur, x));
                if ch != '\n' {
                    glyphs.push(ShapedGlyph {
                        id: ch as u16,
                        x,
                        y: 0.0,
                        utf16_index: cur,
                        cluster_utf16: cur..cur + ch.len_utf16(),
                    });
                    x += 8.0;
                }
                cur += ch.len_utf16();
            }
            carets.push((u16 + len_u16, x));
            max_w = max_w.max(x);
            lines.push(Line {
                index: lines.len(),
                utf16: u16..u16 + len_u16,
                bytes: byte..byte + segment.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: y,
                baseline_y: y + ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    vec![]
                } else {
                    vec![ShapedRun {
                        font: tekes_ui_scene::FontKey(1),
                        utf16: u16..u16 + len_u16,
                        glyphs,
                    }]
                },
                carets,
                graphemes: vec![],
                has_newline: has_nl,
            });
            y += line_h;
            u16 += len_u16;
            byte += segment.len();
        }
        if lines.is_empty() {
            lines.push(Line {
                index: 0,
                utf16: 0..0,
                bytes: 0..0,
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: ascent,
                width: 0.0,
                width_trimmed: 0.0,
                runs: vec![],
                carets: vec![(0, 0.0)],
                graphemes: vec![],
                has_newline: false,
            });
        }
        Rc::new(Paragraph {
            lines,
            height: y.max(line_h),
            width: max_w,
            default_line_height: line_h,
            fonts: vec![FontInfo {
                key: tekes_ui_scene::FontKey(1),
                post_script_name: "Mock".into(),
                size: f64::from(role.style().size),
                is_color: false,
            }],
            utf16_len: text.encode_utf16().count(),
        })
    }
}

impl TextSurfaceTextRenderer for MetricsText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        paragraph: &Paragraph,
        _: Point,
        color: Rgba,
        clip: Rect,
    ) {
        let mut s = String::new();
        for line in &paragraph.lines {
            for run in &line.runs {
                for g in &run.glyphs {
                    if let Some(ch) = char::from_u32(u32::from(g.id)) {
                        s.push(ch);
                    }
                }
            }
        }
        self.pushed.push((s, color, clip));
    }
}

struct MockIcons;
impl IconRenderer for MockIcons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(1), Rc::new(())))
    }
}

#[test]
fn issue_477_cap_height_baseline_and_tabular_ticking_number() {
    let mut text = MetricsText::default();
    let num = TickingNumber::new(1111, 4).unwrap();
    let mut scene = Scene::new();
    let _ = num.draw(
        &mut scene,
        &mut text,
        Point::new(0.0, 0.0),
        proposal::TextRole::UiBody,
        Rgba::rgb8(0, 0, 0),
    );
    assert!(text.tabular_measures > 0);
    assert_eq!(text.tabular_draws, 4);

    // Button & IconTextContent use cap_height + first_baseline for optical vertical centering.
    let cap_h = text.cap_height(proposal::TextRole::UiBody).unwrap();
    let baseline = text
        .first_baseline("Apply", proposal::TextRole::UiBody, 200.0)
        .unwrap();
    let label_h = text
        .measure("Apply", proposal::TextRole::UiBody, 200.0)
        .height;

    let mut button_host = ContentHost::new(Content::new(
        ComponentId(1),
        Button::new((ImageId(4), "Apply")),
    ))
    .unwrap();
    let mut button_scene = Scene::new();
    let button_frame = Rect::new(0.0, 0.0, 200.0, 48.0);
    button_host
        .render(
            &mut button_scene,
            &mut text,
            button_frame,
            button_frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
    let img_rect = button_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Image(q) => Some(q.rect),
            _ => None,
        })
        .unwrap();
    let content = button_host
        .get(ComponentId(1))
        .unwrap()
        .component::<Button>()
        .unwrap()
        .model()
        .layout()
        .unwrap()
        .content;
    let label_top = content.center().y - label_h * 0.5;
    let optical_y = label_top + baseline - cap_h * 0.5;
    assert!((img_rect.center().y - optical_y).abs() <= 0.5);

    let row = IconTextContent::icon_label(
        ComponentId(11),
        "tekes-settings",
        ComponentId(12),
        "Settings",
    )
    .unwrap();
    let mut row_host = ContentHost::new(Content::new(ComponentId(10), row)).unwrap();
    let mut icons = MockIcons;
    let mut with_icons = WithIconRenderer::new(&mut text, &mut icons);
    let row_frame = Rect::new(0.0, 0.0, 200.0, 40.0);
    row_host
        .render(
            &mut Scene::new(),
            &mut with_icons,
            row_frame,
            row_frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
    let icon_frame = row_host.get(ComponentId(11)).unwrap().frame();
    let text_frame = row_host.get(ComponentId(12)).unwrap().frame();
    assert!((icon_frame.center().y - (text_frame.min_y() + baseline - cap_h * 0.5)).abs() <= 0.5);

    // TEXT_ROW baseline alignment across distinct sizes.
    let display_size = text.measure("Big", proposal::TextRole::UiHeading, 200.0);
    let display_bl = text
        .first_baseline("Big", proposal::TextRole::UiHeading, 200.0)
        .unwrap();
    let caption_size = text.measure("small", proposal::TextRole::UiCaption, 200.0);
    let caption_bl = text
        .first_baseline("small", proposal::TextRole::UiCaption, 200.0)
        .unwrap();
    let aligned = layout_measured_children(
        Rect::new(0.0, 0.0, 200.0, 60.0),
        Axis::Horizontal,
        &[
            MeasuredChild::new(display_size).with_first_baseline(display_bl),
            MeasuredChild::new(caption_size).with_first_baseline(caption_bl),
        ],
        6.0,
        proposal::layout::TEXT_ROW,
        AlignmentOverride::default(),
    );
    assert!(
        ((aligned[0].frame.min_y() + display_bl) - (aligned[1].frame.min_y() + caption_bl)).abs()
            <= 0.5
    );
}

#[test]
fn issue_480_toast_and_banner_emit_distinct_non_color_markers_per_tone() {
    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 360.0, 64.0);
    let mut toast_shapes = Vec::new();
    let mut banner_shapes = Vec::new();
    for tone in [
        NoticeTone::Info,
        NoticeTone::Success,
        NoticeTone::Warning,
        NoticeTone::Error,
    ] {
        let mut toast_scene = Scene::new();
        let mut text = MetricsText::default();
        ToastView::default().render(
            &mut toast_scene,
            &mut text,
            &Toast::new("Notice", tone, 5000),
            frame,
            None,
            palette,
            proposal::TextRole::UiBody,
        );
        // Strip colors so geometric equality proves non-color distinction.
        let toast_geom: Vec<(Rect, CornerRadii)> = toast_scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) if q.rect.size.width <= 8.0 && q.rect.size.height <= 8.0 => {
                    Some((q.rect, q.corner_radii))
                }
                _ => None,
            })
            .collect();
        assert!(!toast_geom.is_empty());
        toast_shapes.push(toast_geom);

        let mut banner_scene = Scene::new();
        BannerView::default().render(
            &mut banner_scene,
            &mut text,
            &Banner {
                message: "Notice".into(),
                tone,
                dismissible: true,
                visible: true,
            },
            frame,
            None,
            palette,
            proposal::TextRole::UiBody,
        );
        let banner_geom: Vec<(Rect, CornerRadii)> = banner_scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) if q.rect.size.width <= 8.0 && q.rect.size.height <= 8.0 => {
                    Some((q.rect, q.corner_radii))
                }
                _ => None,
            })
            .collect();
        assert!(!banner_geom.is_empty());
        banner_shapes.push(banner_geom);
    }

    for i in 0..4 {
        for j in (i + 1)..4 {
            assert_ne!(
                toast_shapes[i], toast_shapes[j],
                "Toast tones {i} and {j} must differ geometrically"
            );
            assert_ne!(
                banner_shapes[i], banner_shapes[j],
                "Banner tones {i} and {j} must differ geometrically"
            );
        }
    }
}

#[test]
fn issue_480_rich_diff_paints_non_color_prefixes_without_mutating_copy_text() {
    let diff = DiffView::between("same\nold line", "same\nnew line");
    let doc = RichDocument::from_diff(&diff);
    assert_eq!(doc.text(), "same\nold line\nnew line");
    let mut rich = RichContent::new("diff", 1, doc).unwrap();
    let mut text = MetricsText::default();
    let frame = Rect::new(0.0, 0.0, 320.0, 200.0);
    rich.arrange(&mut text, frame, frame);
    rich.paint(
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT).into(),
    );
    let pushed_strings: Vec<&str> = text.pushed.iter().map(|(s, _, _)| s.as_str()).collect();
    assert!(
        pushed_strings.contains(&"−"),
        "missing removed prefix: {pushed_strings:?}"
    );
    assert!(
        pushed_strings.contains(&"+"),
        "missing added prefix: {pushed_strings:?}"
    );
}

#[test]
fn issue_480_switch_full_row_hit_testing_and_split_view_focus_and_regions() {
    let palette = Palette::from(Theme::LIGHT);
    let mut text = MetricsText::default();
    let mut sw = Switch::default();
    let mut sw_view = SwitchView::new();
    let row_frame = Rect::new(0.0, 0.0, 220.0, 32.0);
    let layout = sw_view.render_labeled(
        &mut Scene::new(),
        &mut text,
        sw,
        row_frame,
        None,
        palette,
        "Auto-save workspace",
    );
    // Click inside the label text, strictly outside the switch track.
    let label_point = layout.label.center();
    assert!(!sw_view.layout().contains(label_point));
    assert!(layout.visible.unwrap().contains(label_point));
    assert!(sw_view.pointer_down(label_point, &sw));
    assert_eq!(
        sw_view.pointer_up(label_point, &mut sw),
        SelectionEvent::Changed
    );
    assert!(sw.checked);

    // Same full-row hit through ContentHost + SwitchContent.
    let mut host = ContentHost::new(Content::new(
        ComponentId(50),
        SwitchContent::new("Auto-save", false),
    ))
    .unwrap();
    host.render(&mut Scene::new(), &mut text, row_frame, row_frame, palette)
        .unwrap();
    let on_label = Point::new(90.0, 16.0);
    assert!(host.event(&ContentEvent::PointerDown(on_label)).consumed);
    assert!(host.event(&ContentEvent::PointerUp(on_label)).changed);
    assert!(
        host.get(ComponentId(50))
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .is_checked()
    );
    // TekesUI#480 full-row hit-testing contract for labeled normal switches:
    // Conflict note: commit c397da14 previously asserted trailing empty space stayed outside
    // Switch's hit target, but selection.rs:1215 (`measure_labeled`) and selection.rs:2654-2655
    // publish the full row `frame`/`visible` for labeled normal switches, causing wide-row AX
    // center clicks (e.g. `Enable provider direct-main`, 293.4pt wide) to miss dead space.
    // Labeled normal switches hit the full visible row (`normalized` clipped by `paint_clip`),
    // while compact (`with_mini`) and unlabeled switches retain their tight slots.
    let wide_frame = Rect::new(0.0, 0.0, 300.0, 32.0);
    let partial_clip = Rect::new(0.0, 2.0, 300.0, 30.0);
    let mut wide_host = ContentHost::new(Content::new(
        ComponentId(51),
        SwitchContent::new("Auto-save", false),
    ))
    .unwrap();
    wide_host
        .render(
            &mut Scene::new(),
            &mut text,
            wide_frame,
            partial_clip,
            palette,
        )
        .unwrap();
    assert_eq!(wide_host.semantics()[0].frame, wide_frame);
    assert_eq!(wide_host.semantics()[0].visible, Some(partial_clip));
    // Wide-row center click (strictly past "Auto-save" text) toggles labeled normal switch.
    let wide_center = wide_frame.center();
    assert!(
        wide_host
            .event(&ContentEvent::PointerDown(wide_center))
            .consumed
    );
    assert!(
        wide_host
            .event(&ContentEvent::PointerUp(wide_center))
            .changed
    );
    assert!(
        wide_host
            .get(ComponentId(51))
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .is_checked()
    );
    // Clipped-out region remains outside the hit target.
    let clipped_out = Point::new(150.0, 1.0);
    assert!(
        !wide_host
            .event(&ContentEvent::PointerDown(clipped_out))
            .consumed
    );
    // Disabled switch ignores clicks at row center and preserves state.
    wide_host
        .get_mut(ComponentId(51))
        .unwrap()
        .component_mut::<SwitchContent>()
        .unwrap()
        .set_disabled(true);
    wide_host
        .render(
            &mut Scene::new(),
            &mut text,
            wide_frame,
            partial_clip,
            palette,
        )
        .unwrap();
    assert!(
        !wide_host
            .event(&ContentEvent::PointerDown(wide_center))
            .consumed
    );
    assert!(
        wide_host
            .get(ComponentId(51))
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .is_checked()
    );

    // Adjacent sibling button in a horizontal row remains independently clickable.
    let sibling_switch = ComponentId(52);
    let sibling_btn = ComponentId(53);
    let row = StackContent::horizontal(
        8.0,
        vec![
            Content::new(sibling_switch, SwitchContent::new("Enable", false)),
            Content::new(sibling_btn, Button::new("Delete")),
        ],
    )
    .with_flexible_child(sibling_switch);
    let mut row_host = ContentHost::new(Content::new(ComponentId(54), row)).unwrap();
    row_host.set_action_events(true);
    row_host
        .render(
            &mut Scene::new(),
            &mut text,
            wide_frame,
            wide_frame,
            palette,
        )
        .unwrap();
    let btn_center = row_host.get(sibling_btn).unwrap().frame().center();
    assert!(
        row_host
            .event(&ContentEvent::PointerDown(btn_center))
            .consumed
    );
    assert!(
        row_host
            .event(&ContentEvent::PointerUp(btn_center))
            .activated
    );
    let actions = row_host.drain_actions();
    assert!(
        actions
            .iter()
            .any(|a| a.target == sibling_btn && a.kind == ContentActionKind::Activate)
    );
    assert!(
        !row_host
            .get(sibling_switch)
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .is_checked()
    );

    // Compact (`with_mini`) labeled switch keeps its tight slot; trailing empty space stays outside.
    let mut mini_host = ContentHost::new(Content::new(
        ComponentId(55),
        SwitchContent::new("Auto-save", false).with_mini(Rgba::rgb8(10, 112, 252), Rgba::gray(1.0)),
    ))
    .unwrap();
    mini_host
        .render(
            &mut Scene::new(),
            &mut text,
            wide_frame,
            wide_frame,
            palette,
        )
        .unwrap();
    let mini_trailing = Point::new(wide_frame.max_x() - 4.0, 16.0);
    assert!(
        !mini_host
            .event(&ContentEvent::PointerDown(mini_trailing))
            .consumed
    );
    let mini_label = Point::new(80.0, 16.0);
    assert!(
        mini_host
            .event(&ContentEvent::PointerDown(mini_label))
            .consumed
    );
    assert!(
        mini_host
            .event(&ContentEvent::PointerUp(mini_label))
            .changed
    );
    assert!(
        mini_host
            .get(ComponentId(55))
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .is_checked()
    );

    // SplitViewContent divider keyboard focus ring + resize_regions().
    let split = SplitViewContent::try_new(SplitViewConstruction {
        config: SplitViewConfig::default(),
        slots: SplitViewSlotIds {
            leading: ComponentId(61),
            trailing: ComponentId(62),
            divider: ComponentId(63),
        },
        leading: Content::new(ComponentId(64), TextContent::new("Left")),
        trailing: Content::new(ComponentId(65), TextContent::new("Right")),
        budget: 64 * 1024 * 1024,
    })
    .unwrap();
    let mut split_host = ContentHost::new(Content::new(ComponentId(60), split)).unwrap();
    let split_frame = Rect::new(0.0, 0.0, 400.0, 200.0);
    let mut unfocused_scene = Scene::new();
    split_host
        .render(
            &mut unfocused_scene,
            &mut text,
            split_frame,
            split_frame,
            palette,
        )
        .unwrap();
    let regions = split_host
        .get(ComponentId(60))
        .unwrap()
        .component::<SplitViewContent>()
        .unwrap()
        .resize_regions();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].1, Axis::Horizontal);

    assert!(split_host.focus(Some(ComponentId(63)), true));
    let mut focused_scene = Scene::new();
    split_host
        .render(
            &mut focused_scene,
            &mut text,
            split_frame,
            split_frame,
            palette,
        )
        .unwrap();
    let focus_border = palette.color("border-focused").unwrap();
    assert!(focused_scene.primitives().iter().any(|p| matches!(
        p,
        Primitive::Quad(q) if q.fill.a == 0.0 && q.border_color == focus_border
    )));
    assert!(!unfocused_scene.primitives().iter().any(|p| matches!(
        p,
        Primitive::Quad(q) if q.fill.a == 0.0 && q.border_color == focus_border
    )));
}

#[test]
fn issue_481_slider_vertical_hit_slop_and_fine_precision() {
    let palette = Palette::from(Theme::LIGHT);
    let mut model = Slider::new(50.0, 0.0, 100.0, 0.5).unwrap();
    let mut view = SliderView::new();
    // Compact frame where track is centered at y = 28 (height 4pt -> y = 26..30).
    let frame = Rect::new(20.0, 20.0, 200.0, 16.0);
    let layout = view.render(&mut Scene::new(), model, frame, None, palette);
    let track = layout.track;

    let above = Point::new(track.center().x, track.min_y() - 14.0);
    let below = Point::new(track.center().x, track.max_y() + 14.0);
    assert!(view.pointer_down(above, &mut model));
    assert!(view.pointer_up(above, &model));
    assert!(view.pointer_down(below, &mut model));

    let start_x = track.center().x;
    view.pointer_move_with_precision(Point::new(start_x, track.center().y), &mut model, false);
    let base_val = model.value();
    let delta_x = track.size.width * 0.2;
    view.pointer_move_with_precision(
        Point::new(start_x + delta_x, track.center().y),
        &mut model,
        true,
    );
    let fine_delta = (model.value() - base_val).abs();
    assert!(
        fine_delta > 0.0 && fine_delta <= 3.0,
        "fine scrub moved by {fine_delta} instead of coarse 20.0"
    );

    // Extreme range (-f64::MAX..=f64::MAX) stays finite during fine scrub.
    let mut extreme = Slider::new(0.0, -f64::MAX, f64::MAX, 1.0).unwrap();
    let mut extreme_view = SliderView::new();
    let extreme_layout = extreme_view.render(&mut Scene::new(), extreme, frame, None, palette);
    assert!(extreme_view.pointer_down(extreme_layout.thumb.center(), &mut extreme));
    extreme_view.pointer_move_with_precision(
        Point::new(
            extreme_layout.thumb.center().x + 20.0,
            extreme_layout.thumb.center().y,
        ),
        &mut extreme,
        true,
    );
    assert!(extreme.value().is_finite());
}

#[test]
fn issue_483_container_breakpoints_and_concentric_radii_in_dialog_and_popover() {
    assert_eq!(container_breakpoints::SINGLE_ACTION_ROW_BELOW, 320.0);
    assert_eq!(
        container_breakpoints::SECONDARY_ACTIONS_OVERFLOW_BELOW,
        384.0
    );
    assert_eq!(container_breakpoints::LABELS_COMPACT_BELOW, 480.0);
    assert_eq!(container_breakpoints::EXPANDED_MIN, 576.0);

    let palette = Palette::from(Theme::LIGHT);
    let mut text = MetricsText::default();

    // Constrained dialog where margin < 16pt produces non-zero concentric button radius.
    let mut dialog = DialogView::default();
    dialog.show(1);
    let mut dialog_scene = Scene::new();
    let preview = Rect::new(0.0, 0.0, 360.0, 200.0);
    let _ = dialog.render(
        &mut dialog_scene,
        &mut text,
        "Confirm",
        preview,
        None,
        palette,
        proposal::TextRole::UiBody,
        false,
    );
    dialog.focus_button(1);
    let mut focused_dialog_scene = Scene::new();
    let dialog_layout = dialog
        .render(
            &mut focused_dialog_scene,
            &mut text,
            "Confirm",
            preview,
            None,
            palette,
            proposal::TextRole::UiBody,
            false,
        )
        .unwrap();
    let dialog_outer = proposal::metric("radius", "c-dialog-radius").unwrap();
    let btn1 = dialog_layout.buttons[1].frame;
    let dialog_inset = (btn1.min_x() - dialog_layout.modal.min_x())
        .min(dialog_layout.modal.max_x() - btn1.max_x())
        .min(dialog_layout.modal.max_y() - btn1.max_y())
        .max(0.0);
    let expected_dialog_btn_radius = CornerRadius::concentric(dialog_outer, dialog_inset);
    let focus_border = palette.color("border-focused").unwrap();
    let dialog_btn_quad = focused_dialog_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Quad(q) if q.rect == btn1 && q.border_color != focus_border => Some(q),
            _ => None,
        })
        .expect("dialog button quad");
    assert_eq!(
        dialog_btn_quad.corner_radii,
        CornerRadii::uniform(expected_dialog_btn_radius)
    );

    // Popover dismiss button derives concentric radius from radius-floating and its inset.
    let mut popover_model = Popover::default();
    let mut popover = PopoverView::default();
    popover.show(&mut popover_model, 1);
    let mut popover_scene = Scene::new();
    let _ = popover.render_with_text_content(
        &mut popover_scene,
        &mut text,
        &popover_model,
        Rect::new(10.0, 10.0, 40.0, 24.0),
        Size::new(200.0, 120.0),
        Rect::new(0.0, 0.0, 400.0, 300.0),
        None,
        palette,
        proposal::TextRole::UiBody,
        "test",
        |_, _, _| {},
    );
    popover.focus_dismiss(true, true);
    let mut focused_popover_scene = Scene::new();
    let popover_layout = popover.render_with_text_content(
        &mut focused_popover_scene,
        &mut text,
        &popover_model,
        Rect::new(10.0, 10.0, 40.0, 24.0),
        Size::new(200.0, 120.0),
        Rect::new(0.0, 0.0, 400.0, 300.0),
        None,
        palette,
        proposal::TextRole::UiBody,
        "test",
        |_, _, _| {},
    );
    let popover_outer = proposal::metric("radius", "radius-floating").unwrap();
    let expected_popover_btn_radius = CornerRadius::concentric(popover_outer, 12.0);
    assert!(focused_popover_scene.primitives().iter().any(|p| matches!(
        p,
        Primitive::Quad(q)
            if q.rect.min_x() > popover_layout.frame.min_x()
                && q.rect.max_y() < popover_layout.frame.max_y()
                && q.corner_radii == CornerRadii::uniform(expected_popover_btn_radius)
    )));
}
