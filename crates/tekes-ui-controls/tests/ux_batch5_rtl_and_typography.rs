use std::rc::Rc;

use tekes_ui_controls::collections_view::{DataTableView, TreeView};
use tekes_ui_controls::composition::*;
use tekes_ui_controls::extended::{Banner, DataTable, NoticeTone, Toast, Tree};
use tekes_ui_controls::feedback_view::{BannerView, FieldView, NumberFieldView, ToastView};
use tekes_ui_controls::layout::LayoutDirection;
use tekes_ui_controls::layout_view::{IconRenderer, TabsView};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, Field, NumberField, TextSurfaceHost,
    TextSurfaceTextRenderer,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{LabelLayout, LabelOptions, LabelOverflow, Line, Paragraph, TypographyOptions};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

#[derive(Default)]
struct RecordingText {
    direction: LayoutDirection,
    draws: Vec<(String, Rect, ButtonTextAlign)>,
    icon_draws: Vec<(String, Rect)>,
}

impl IconRenderer for RecordingText {
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(tekes_ui_scene::ImageId(7), Rc::new(())))
    }

    fn draw_icon(&mut self, _: &mut Scene, name: &str, rect: Rect, _: Rgba) {
        self.icon_draws.push((name.to_owned(), rect));
    }
}

impl ButtonTextRenderer for RecordingText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(self)
    }

    fn measure(&mut self, s: &str, role: proposal::TextRole, width: f32) -> Size {
        Size::new(
            (s.chars().count() as f32 * 8.0).min(width.max(0.0)),
            role.style().line_height,
        )
    }

    fn first_line_height(&mut self, _: &str, role: proposal::TextRole, _: f32) -> f32 {
        role.style().line_height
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
        self.draws.push((label.to_owned(), rect, align));
    }

    fn layout_direction(&self) -> LayoutDirection {
        self.direction
    }
}

fn find_draw(draws: &[(String, Rect, ButtonTextAlign)], label: &str) -> Rect {
    draws
        .iter()
        .find(|(text, _, _)| text == label)
        .unwrap_or_else(|| panic!("expected draw for {label:?}"))
        .1
}

#[test]
fn toast_and_banner_mirror_horizontally_in_rtl_and_preserve_ltr() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(20.0, 30.0, 440.0, 64.0);
    let role = proposal::TextRole::UiBody;

    // Toast with action button (unstacked).
    let mut toast_model = Toast::new("Saved document", NoticeTone::Success, 3000);
    let mut ltr_toast = ToastView::default();
    ltr_toast.set_action_label(Some("Undo".into()));
    let mut ltr_text = RecordingText::default();
    let mut ltr_scene = Scene::new();
    let ltr_layout = ltr_toast.render(
        &mut ltr_scene,
        &mut ltr_text,
        &toast_model,
        frame,
        Some(frame),
        palette,
        role,
    );
    let ltr_dismiss = ltr_toast.logical_focus_target().unwrap();
    let ltr_action = ltr_toast.logical_action_focus_target().unwrap();
    let ltr_msg = find_draw(&ltr_text.draws, "Saved document");
    assert!(ltr_msg.max_x() < ltr_action.min_x());
    assert!(ltr_action.max_x() < ltr_dismiss.min_x());

    let mut rtl_toast = ToastView::default();
    rtl_toast.set_action_label(Some("Undo".into()));
    let mut rtl_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    let mut rtl_scene = Scene::new();
    let rtl_layout = rtl_toast.render(
        &mut rtl_scene,
        &mut rtl_text,
        &toast_model,
        frame,
        Some(frame),
        palette,
        role,
    );
    let rtl_dismiss = rtl_toast.logical_focus_target().unwrap();
    let rtl_action = rtl_toast.logical_action_focus_target().unwrap();
    let rtl_msg = find_draw(&rtl_text.draws, "Saved document");

    assert_eq!(
        rtl_layout.content,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.content)
    );
    assert_eq!(rtl_msg, LayoutDirection::Rtl.mirror_rect(frame, ltr_msg));
    assert_eq!(
        rtl_dismiss,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_dismiss)
    );
    assert_eq!(
        rtl_action,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_action)
    );
    assert!(rtl_dismiss.max_x() < rtl_action.min_x());
    assert!(rtl_action.max_x() < rtl_msg.min_x());

    // Hit-testing dismiss at the mirrored RTL position succeeds.
    assert!(rtl_toast.pointer_down(rtl_dismiss.center()));
    assert!(rtl_toast.pointer_up(&mut toast_model, rtl_dismiss.center()));
    assert!(!toast_model.visible);

    // Banner with dismiss button.
    let mut banner_model = Banner {
        message: "Sync complete".into(),
        tone: NoticeTone::Info,
        dismissible: true,
        visible: true,
    };
    let mut ltr_banner = BannerView::default();
    let mut ltr_b_text = RecordingText::default();
    ltr_banner.render(
        &mut Scene::new(),
        &mut ltr_b_text,
        &banner_model,
        frame,
        Some(frame),
        palette,
        role,
    );
    let ltr_b_dismiss = ltr_banner.logical_focus_target().unwrap();
    let ltr_b_msg = find_draw(&ltr_b_text.draws, "Sync complete");

    let mut rtl_banner = BannerView::default();
    let mut rtl_b_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    rtl_banner.render(
        &mut Scene::new(),
        &mut rtl_b_text,
        &banner_model,
        frame,
        Some(frame),
        palette,
        role,
    );
    let rtl_b_dismiss = rtl_banner.logical_focus_target().unwrap();
    let rtl_b_msg = find_draw(&rtl_b_text.draws, "Sync complete");

    assert_eq!(
        rtl_b_dismiss,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_b_dismiss)
    );
    assert_eq!(
        rtl_b_msg,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_b_msg)
    );
    assert!(rtl_b_dismiss.max_x() < rtl_b_msg.min_x());

    assert!(rtl_banner.pointer_down(rtl_b_dismiss.center()));
    assert!(rtl_banner.pointer_up(&mut banner_model, rtl_b_dismiss.center()));
    assert!(!banner_model.visible);
}

#[test]
fn field_and_number_field_mirror_slots_in_rtl_and_preserve_ltr() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(16.0, 24.0, 280.0, 88.0);
    let role = proposal::TextRole::UiBody;
    let field = Field {
        label: "Workspace".into(),
        help: "Visible to team".into(),
        error: None,
        required: true,
    };

    let mut ltr_view = FieldView::default();
    let mut ltr_text = RecordingText::default();
    let ltr_layout = ltr_view.render(
        &mut Scene::new(),
        &mut ltr_text,
        &field,
        frame,
        Some(frame),
        palette,
        role,
    );
    let ltr_mark = ltr_layout.required_mark.unwrap();
    assert!(ltr_mark.min_x() > ltr_layout.label.min_x());

    let mut rtl_view = FieldView::default();
    let mut rtl_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    let rtl_layout = rtl_view.render(
        &mut Scene::new(),
        &mut rtl_text,
        &field,
        frame,
        Some(frame),
        palette,
        role,
    );
    let rtl_mark = rtl_layout.required_mark.unwrap();

    assert_eq!(
        rtl_layout.label,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.label)
    );
    assert_eq!(rtl_mark, LayoutDirection::Rtl.mirror_rect(frame, ltr_mark));
    assert_eq!(
        rtl_layout.slot,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.slot)
    );
    assert_eq!(
        rtl_layout.message,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.message)
    );
    assert_eq!(
        find_draw(&rtl_text.draws, "*"),
        LayoutDirection::Rtl.mirror_rect(frame, find_draw(&ltr_text.draws, "*"))
    );

    // NumberField stepper mirrors minus/plus buttons horizontally.
    let num_frame = Rect::new(16.0, 140.0, 180.0, 32.0);
    let num_model = NumberField::new(4.0, 0.0, 10.0, 1.0).unwrap();

    let mut ltr_num_view = NumberFieldView::default();
    let ltr_num = ltr_num_view.render(
        &mut Scene::new(),
        &mut RecordingText::default(),
        &num_model,
        num_frame,
        Some(num_frame),
        palette,
        role,
    );
    assert!(ltr_num.decrement.frame.max_x() < ltr_num.increment.frame.min_x());

    let mut rtl_num_view = NumberFieldView::default();
    let rtl_num = rtl_num_view.render(
        &mut Scene::new(),
        &mut RecordingText {
            direction: LayoutDirection::Rtl,
            ..Default::default()
        },
        &num_model,
        num_frame,
        Some(num_frame),
        palette,
        role,
    );
    assert_eq!(
        rtl_num.decrement.frame,
        LayoutDirection::Rtl.mirror_rect(num_frame, ltr_num.decrement.frame)
    );
    assert_eq!(
        rtl_num.increment.frame,
        LayoutDirection::Rtl.mirror_rect(num_frame, ltr_num.increment.frame)
    );
    assert_eq!(
        rtl_num.value,
        LayoutDirection::Rtl.mirror_rect(num_frame, ltr_num.value)
    );
    assert!(rtl_num.increment.frame.max_x() < rtl_num.decrement.frame.min_x());
}

#[test]
fn tree_view_mirrors_depth_indent_and_disclosure_chevron_in_rtl() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(10.0, 20.0, 300.0, 160.0);

    let mut tree = Tree::default();
    let root = tree.add("Folder", None).unwrap();
    let _child = tree.add("Item", Some(root)).unwrap();
    assert!(tree.toggle(root));

    let mut ltr_view = TreeView::new();
    let mut ltr_text = RecordingText::default();
    let mut ltr_scene = Scene::new();
    let ltr_layout = ltr_view.render(
        &mut ltr_scene,
        &mut ltr_text,
        &tree,
        frame,
        Some(frame),
        palette,
    );
    ltr_view.render_icons(&mut ltr_scene, &mut ltr_text, Some(frame), palette, 16.0);

    let ltr_root_label = find_draw(&ltr_text.draws, "Folder");
    let ltr_icon = ltr_text.icon_draws[0].1;
    assert!(ltr_icon.max_x() <= ltr_root_label.min_x());
    assert!(ltr_layout.items[1].frame.min_x() > ltr_layout.items[0].frame.min_x());

    let mut rtl_view = TreeView::new();
    let mut rtl_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    let mut rtl_scene = Scene::new();
    let rtl_layout = rtl_view.render(
        &mut rtl_scene,
        &mut rtl_text,
        &tree,
        frame,
        Some(frame),
        palette,
    );
    rtl_view.render_icons(&mut rtl_scene, &mut rtl_text, Some(frame), palette, 16.0);

    assert_eq!(
        rtl_layout.items[0].frame,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.items[0].frame)
    );
    assert_eq!(
        rtl_layout.items[1].frame,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.items[1].frame)
    );
    assert!(
        rtl_layout.items[1].frame.max_x() < rtl_layout.items[0].frame.max_x(),
        "depth indentation must sit on the right edge in RTL"
    );
    assert_eq!(rtl_layout.items[1].frame.min_x(), frame.min_x());

    let rtl_root_label = find_draw(&rtl_text.draws, "Folder");
    let rtl_icon = rtl_text.icon_draws[0].1;
    assert!(
        rtl_icon.min_x() >= rtl_root_label.max_x(),
        "disclosure icon ({rtl_icon:?}) must sit to the right of label ({rtl_root_label:?}) in RTL"
    );
    assert_eq!(
        rtl_root_label,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_root_label)
    );
}

#[test]
fn data_table_view_mirrors_columns_headers_cells_and_offscreen_mounted_bounds_in_rtl() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(20.0, 20.0, 360.0, 200.0);
    let model = DataTable::new(2, 3);
    let headers = vec!["Name".into(), "Role".into(), "Status".into()];
    let rows = vec![
        vec!["Ada".into(), "Engineer".into(), "Active".into()],
        vec!["Grace".into(), "Lead".into(), "Idle".into()],
    ];
    let order = vec![0, 1];

    let mut ltr_view = DataTableView::new();
    let mut ltr_text = RecordingText::default();
    let ltr_layout = ltr_view.render(
        &mut Scene::new(),
        &mut ltr_text,
        &model,
        &headers,
        &rows,
        &order,
        frame,
        Some(frame),
        palette,
    );

    let mut rtl_view = DataTableView::new();
    let mut rtl_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    let rtl_layout = rtl_view.render(
        &mut Scene::new(),
        &mut rtl_text,
        &model,
        &headers,
        &rows,
        &order,
        frame,
        Some(frame),
        palette,
    );

    for col in 0..3 {
        assert_eq!(
            rtl_layout.columns[col],
            LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.columns[col])
        );
        assert_eq!(
            rtl_layout.headers[col].frame,
            LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.headers[col].frame)
        );
    }
    assert!(rtl_layout.columns[0].min_x() > rtl_layout.columns[1].max_x() - 0.01);
    assert!(rtl_layout.columns[1].min_x() > rtl_layout.columns[2].max_x() - 0.01);

    for label in ["Name", "Role", "Status", "Ada", "Engineer", "Active"] {
        let ltr_rect = find_draw(&ltr_text.draws, label);
        let rtl_rect = find_draw(&rtl_text.draws, label);
        assert_eq!(
            rtl_rect,
            LayoutDirection::Rtl.mirror_rect(frame, ltr_rect),
            "table draw {label:?} must mirror horizontally"
        );
    }

    // Offscreen mounted_bounds branch also produces mirrored column/header layout.
    let offscreen_clip = Some(Rect::new(0.0, 5000.0, 360.0, 200.0));
    let offscreen_rtl = rtl_view.render(
        &mut Scene::new(),
        &mut rtl_text,
        &model,
        &headers,
        &rows,
        &order,
        frame,
        offscreen_clip,
        palette,
    );
    assert!(offscreen_rtl.visible.is_none());
    for col in 0..3 {
        assert_eq!(offscreen_rtl.columns[col], rtl_layout.columns[col]);
        assert_eq!(
            offscreen_rtl.headers[col].frame,
            rtl_layout.headers[col].frame
        );
    }
}

#[test]
fn tabs_view_mirrors_tab_order_and_close_button_in_rtl() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(10.0, 10.0, 520.0, 40.0);
    let labels = ["Overview", "Details", "Logs"];
    let role = proposal::TextRole::UiBody;

    let mut ltr_tabs = TabsView::new(3);
    ltr_tabs.set_closable(0, true);
    let mut ltr_text = RecordingText::default();
    let ltr_layout = ltr_tabs.render(
        &mut Scene::new(),
        &mut ltr_text,
        &labels,
        frame,
        Some(frame),
        palette,
        role,
        false,
    );
    let ltr_close = ltr_layout.close_buttons[0].unwrap().frame;
    let ltr_tab0_label = find_draw(&ltr_text.draws, "Overview");
    assert!(ltr_close.min_x() >= ltr_tab0_label.max_x());

    let mut rtl_tabs = TabsView::new(3);
    rtl_tabs.set_closable(0, true);
    let mut rtl_text = RecordingText {
        direction: LayoutDirection::Rtl,
        ..Default::default()
    };
    let rtl_layout = rtl_tabs.render(
        &mut Scene::new(),
        &mut rtl_text,
        &labels,
        frame,
        Some(frame),
        palette,
        role,
        false,
    );

    for i in 0..3 {
        assert_eq!(
            rtl_layout.items[i].frame,
            LayoutDirection::Rtl.mirror_rect(frame, ltr_layout.items[i].frame)
        );
    }
    assert!(rtl_layout.items[0].frame.min_x() > rtl_layout.items[1].frame.max_x());
    assert!(rtl_layout.items[1].frame.min_x() > rtl_layout.items[2].frame.max_x());
    assert_eq!(rtl_layout.items[0].frame.max_x(), frame.max_x());

    let rtl_close = rtl_layout.close_buttons[0].unwrap().frame;
    let rtl_tab0_label = find_draw(&rtl_text.draws, "Overview");
    assert_eq!(
        rtl_close,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_close)
    );
    assert_eq!(
        rtl_tab0_label,
        LayoutDirection::Rtl.mirror_rect(frame, ltr_tab0_label)
    );
    assert!(
        rtl_close.max_x() <= rtl_tab0_label.min_x(),
        "close button ({rtl_close:?}) must sit on trailing (left) side of tab label ({rtl_tab0_label:?}) in RTL"
    );

    // Clicking the mirrored close button fires close_request for tab 0.
    assert_eq!(rtl_tabs.pointer_down_at(rtl_close.center()), Some(0));
    rtl_tabs.pointer_up_at(rtl_close.center());
    assert_eq!(rtl_tabs.take_close_request(), Some(0));
}

#[derive(Default)]
struct TypographyHost {
    label_calls: Vec<(String, LabelOptions)>,
    typography_calls: Vec<(String, LabelOptions, TypographyOptions)>,
}

impl TypographyHost {
    fn dummy_layout(text: &str, role: proposal::TextRole, width: f32) -> Rc<LabelLayout> {
        let line_h = f64::from(role.style().line_height);
        let utf16_len = text.encode_utf16().count();
        let line_w = (text.chars().count() as f64 * 7.0).min(f64::from(width.max(1.0)));
        let paragraph = Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..utf16_len,
                bytes: 0..text.len(),
                ascent: line_h * 0.8,
                descent: line_h * 0.2,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: line_h * 0.8,
                width: line_w,
                width_trimmed: line_w,
                runs: Vec::new(),
                carets: vec![(0, 0.0), (utf16_len, line_w)],
                graphemes: Vec::new(),
                has_newline: false,
            }],
            height: line_h,
            width: line_w,
            default_line_height: line_h,
            fonts: Vec::new(),
            utf16_len,
        };
        Rc::new(LabelLayout::new(
            text,
            paragraph,
            f64::from(width),
            0.0,
            Vec::new(),
        ))
    }
}

impl ButtonTextRenderer for TypographyHost {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }

    fn measure(&mut self, s: &str, role: proposal::TextRole, width: f32) -> Size {
        Size::new(
            (s.chars().count() as f32 * 7.0).min(width.max(0.0)),
            role.style().line_height,
        )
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

impl TextSurfaceTextRenderer for TypographyHost {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
}

impl TextSurfaceHost for TypographyHost {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        Rc::new(
            Self::dummy_layout(text, role, width.unwrap_or(200.0))
                .paragraph()
                .clone(),
        )
    }

    fn shape_label(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.label_calls.push((text.to_owned(), options));
        Some(Self::dummy_layout(text, role, width))
    }

    fn shape_label_with_typography(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
        typography: TypographyOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.typography_calls
            .push((text.to_owned(), options, typography));
        Some(Self::dummy_layout(text, role, width))
    }
}

#[test]
fn content_with_typography_routes_default_to_shape_label_and_non_default_to_typography_host() {
    let palette: Palette = Theme::LIGHT.into();
    let frame = Rect::new(0.0, 0.0, 240.0, 120.0);

    // 1. Default TypographyOptions routes through shape_label, preserving existing fast path.
    let default_node = Content::new(ComponentId(1), TextContent::new("Default typography"))
        .with_typography(TypographyOptions::default())
        .unwrap();
    let mut default_host = ContentHost::new(default_node).unwrap();
    let mut host_svc = TypographyHost::default();
    default_host
        .render(&mut Scene::new(), &mut host_svc, frame, frame, palette)
        .unwrap();
    assert!(
        !host_svc.label_calls.is_empty(),
        "default TypographyOptions must route through shape_label"
    );
    assert!(
        host_svc.typography_calls.is_empty(),
        "default TypographyOptions must not invoke shape_label_with_typography"
    );

    // 2. Non-default TypographyOptions on TextContent routes to shape_label_with_typography.
    let crafted = TypographyOptions::default()
        .with_widow_suppression(true)
        .with_optical_sizing(true);
    let crafted_node = Content::new(ComponentId(2), TextContent::new("Crafted headline"))
        .with_label_layout(LabelOptions::single_line(LabelOverflow::TailEllipsis))
        .unwrap()
        .with_typography(crafted)
        .unwrap();
    let mut crafted_host = ContentHost::new(crafted_node).unwrap();
    let mut crafted_svc = TypographyHost::default();
    crafted_host
        .render(&mut Scene::new(), &mut crafted_svc, frame, frame, palette)
        .unwrap();
    assert!(crafted_svc.label_calls.is_empty());
    assert!(
        crafted_svc
            .typography_calls
            .iter()
            .any(|(text, opts, typo)| {
                text == "Crafted headline"
                    && *opts == LabelOptions::single_line(LabelOverflow::TailEllipsis)
                    && *typo == crafted
            })
    );

    // 3. Non-default TypographyOptions on Button also routes to shape_label_with_typography.
    let button_typo = TypographyOptions::default().with_hanging_punctuation(true);
    let button_node = Content::new(ComponentId(3), Button::new("“Quoted”"))
        .with_typography(button_typo)
        .unwrap();
    let mut button_host = ContentHost::new(button_node).unwrap();
    let mut button_svc = TypographyHost::default();
    button_host
        .render(&mut Scene::new(), &mut button_svc, frame, frame, palette)
        .unwrap();
    assert!(button_svc.label_calls.is_empty());
    assert!(
        button_svc
            .typography_calls
            .iter()
            .any(|(text, _, typo)| text == "“Quoted”" && *typo == button_typo)
    );

    // 4. Unsupported container rejects with UnsupportedLabelLayout.
    let err = Content::new(ComponentId(4), StackContent::vertical(4.0, vec![]))
        .with_typography(TypographyOptions::default())
        .unwrap_err();
    assert_eq!(
        err,
        CompositionError::UnsupportedLabelLayout(ComponentId(4))
    );
}
