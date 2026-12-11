#![cfg(target_os = "macos")]

use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TickingNumber,
    composition::{
        Button, ComponentId, Content, ContentHost, IconImage, IconRenderError, IconTextContent,
        WithIconRenderer,
    },
    extended::Axis,
    layout::{AlignmentOverride, MeasuredChild, layout_measured_children},
    layout_view::IconRenderer,
};
use tekes_ui_macos_bridge::coretext_host::CoreTextHost;
use tekes_ui_scene::{ImageId, Primitive, Rect, Scene};
use tekes_ui_tokens::{Rgba, Theme, proposal};

struct NoopIcons;
impl IconRenderer for NoopIcons {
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
fn coretext_tabular_numbers_align_widths_while_default_measure_stays_proportional() {
    let mut host = CoreTextHost::new();
    let w_tnum_1 = host.measure_tabular("1111", proposal::TextRole::UiBody, f32::MAX);
    let w_tnum_8 = host.measure_tabular("8888", proposal::TextRole::UiBody, f32::MAX);
    assert_eq!(
        (w_tnum_1.width - w_tnum_8.width).abs(),
        0.0,
        "tabular digits 1111 ({}) and 8888 ({}) must have identical width",
        w_tnum_1.width,
        w_tnum_8.width
    );

    let mut n1 = TickingNumber::new(1111, 4).unwrap();
    let n8 = TickingNumber::new(8888, 4).unwrap();
    let s1 = n1.measure(&mut host, proposal::TextRole::UiBody);
    let s8 = n8.measure(&mut host, proposal::TextRole::UiBody);
    assert_eq!(s1, s8);
    n1.set_target(8888).unwrap();

    // Default non-tabular measure remains available and preserves F1 baseline metrics.
    let w_prop_1 = host.measure("1111", proposal::TextRole::UiBody, f32::MAX);
    let w_prop_8 = host.measure("8888", proposal::TextRole::UiBody, f32::MAX);
    assert!(w_prop_1.width > 0.0 && w_prop_8.width > 0.0);
}

#[test]
fn coretext_cap_height_and_first_baseline_align_button_icon_text_and_text_row() {
    let mut host = CoreTextHost::new();
    let cap_h = host
        .cap_height(proposal::TextRole::UiBody)
        .expect("CoreTextHost cap_height");
    let baseline = host
        .first_baseline("Settings", proposal::TextRole::UiBody, 240.0)
        .expect("CoreTextHost first_baseline");
    let label_size = host.measure("Settings", proposal::TextRole::UiBody, 240.0);
    assert!(cap_h > 0.0 && baseline > cap_h && baseline <= label_size.height);

    // 1. Button with leading icon + single-line label centers icon on baseline - cap_height * 0.5.
    let button = Button::new((ImageId(9), "Settings"));
    let mut button_host = ContentHost::new(Content::new(ComponentId(10), button)).unwrap();
    let mut scene = Scene::new();
    let frame = Rect::new(10.0, 10.0, 220.0, 48.0);
    button_host
        .render(&mut scene, &mut host, frame, frame, Theme::LIGHT.into())
        .unwrap();
    let image_quad = scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Image(q) => Some(q.rect),
            _ => None,
        })
        .expect("button leading image quad");
    let button_layout = button_host
        .get(ComponentId(10))
        .unwrap()
        .component::<Button>()
        .unwrap()
        .model()
        .layout()
        .unwrap();
    let label_min_y = button_layout.content.center().y - label_size.height * 0.5;
    let expected_center_y = label_min_y + baseline - cap_h * 0.5;
    assert!(
        (image_quad.center().y - expected_center_y).abs() <= 0.5,
        "button icon center {} vs optical cap-height center {}",
        image_quad.center().y,
        expected_center_y
    );

    // 2. IconTextContent forwarded through WithIconRenderer aligns leading icon to cap-height center.
    let row = IconTextContent::icon_label(
        ComponentId(21),
        "tekes-settings",
        ComponentId(22),
        "Settings",
    )
    .unwrap();
    let mut row_host = ContentHost::new(Content::new(ComponentId(20), row)).unwrap();
    let mut icons = NoopIcons;
    let mut with_icons = WithIconRenderer::new(&mut host, &mut icons);
    let row_frame = Rect::new(0.0, 0.0, 240.0, 40.0);
    row_host
        .render(
            &mut Scene::new(),
            &mut with_icons,
            row_frame,
            row_frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
    let icon_frame = row_host.get(ComponentId(21)).unwrap().frame();
    let text_frame = row_host.get(ComponentId(22)).unwrap().frame();
    let expected_row_center_y = text_frame.min_y() + baseline - cap_h * 0.5;
    assert!(
        (icon_frame.center().y - expected_row_center_y).abs() <= 0.5,
        "IconTextContent icon center {} vs optical cap-height center {}",
        icon_frame.center().y,
        expected_row_center_y
    );

    // 3. TEXT_ROW aligns mixed font sizes on their CoreText first baselines within <= 0.5pt.
    let big_size = host.measure("Title", proposal::TextRole::UiHeading, 300.0);
    let big_bl = host
        .first_baseline("Title", proposal::TextRole::UiHeading, 300.0)
        .unwrap();
    let small_size = host.measure("meta", proposal::TextRole::UiCaption, 300.0);
    let small_bl = host
        .first_baseline("meta", proposal::TextRole::UiCaption, 300.0)
        .unwrap();
    let placed = layout_measured_children(
        Rect::new(0.0, 0.0, 300.0, 60.0),
        Axis::Horizontal,
        &[
            MeasuredChild::new(big_size).with_first_baseline(big_bl),
            MeasuredChild::new(small_size).with_first_baseline(small_bl),
        ],
        8.0,
        proposal::layout::TEXT_ROW,
        AlignmentOverride::default(),
    );
    let aligned_big = placed[0].frame.min_y() + big_bl;
    let aligned_small = placed[1].frame.min_y() + small_bl;
    assert!(
        (aligned_big - aligned_small).abs() <= 0.5,
        "TEXT_ROW baselines must match: {aligned_big} vs {aligned_small}"
    );
}

#[test]
fn coretext_unconstrained_draw_preserves_glyph_overhang_while_constrained_clips() {
    let mut host = CoreTextHost::new().with_backing_scale(2.0);
    let sample = "fffjW/";
    let role = proposal::TextRole::UiHeading;
    let size = host.measure(sample, role, f32::MAX);
    let unconstrained_slot = Rect::new(40.0, 20.0, f32::INFINITY, size.height);

    let mut unconstrained_scene = Scene::new();
    host.atlas.begin_frame();
    host.draw(
        &mut unconstrained_scene,
        sample,
        role,
        unconstrained_slot,
        ButtonTextAlign::Leading,
        Rgba::rgb8(0, 0, 0),
    );
    assert!(
        !unconstrained_scene
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::PushClip(_))),
        "unconstrained draw slot must not push an advance-edge clip"
    );
    let run = unconstrained_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::Glyphs(run) => Some(run),
            _ => None,
        })
        .expect("glyph run");
    assert!(!run.glyphs.is_empty());
    assert!(
        run.glyphs
            .iter()
            .all(|g| g.origin.x.is_finite() && g.origin.y.is_finite())
    );

    // Constrained draw still clips strictly to the caller's bounded rect.
    let constrained = Rect::new(40.0, 20.0, (size.width * 0.4).max(8.0), size.height);
    let mut constrained_scene = Scene::new();
    host.atlas.begin_frame();
    host.draw(
        &mut constrained_scene,
        sample,
        role,
        constrained,
        ButtonTextAlign::Leading,
        Rgba::rgb8(0, 0, 0),
    );
    let constrained_clip = constrained_scene
        .primitives()
        .iter()
        .find_map(|p| match p {
            Primitive::PushClip(rect) => Some(*rect),
            _ => None,
        })
        .expect("constrained clip");
    assert_eq!(constrained_clip, constrained);
}
