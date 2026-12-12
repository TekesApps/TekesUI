use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, Field,
    composition::{
        Button, ComponentId, Content, ContentHost, ContentTheme, DialogContent,
        ModalViewportContent, TextContent,
    },
    feedback_view::{DialogView, FieldPresentation, FieldView, StatusBadgeView},
};
use tekes_ui_scene::{Primitive, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Spacing, Theme, proposal};

struct ScaleText {
    type_scale: f32,
    reduce_transparency: bool,
}

impl ScaleText {
    fn new(type_scale: f32, reduce_transparency: bool) -> Self {
        Self {
            type_scale,
            reduce_transparency,
        }
    }
}

impl ButtonTextRenderer for ScaleText {
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let style = role.style();
        let w = (text.chars().count() as f32 * style.size * 0.6 * self.type_scale)
            .min(max_width.max(0.0));
        Size::new(w, style.line_height * self.type_scale)
    }

    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        role.style().size * self.type_scale
    }

    fn reduce_transparency(&self) -> bool {
        self.reduce_transparency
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

fn viewport_quad_alphas(scene: &Scene, viewport: Rect) -> Vec<f32> {
    scene
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) | Primitive::KeyedQuad { quad: q, .. } if q.rect == viewport => {
                Some(q.fill.a)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn status_badge_and_field_view_scale_with_resolved_font_size() {
    let mut text_1x = ScaleText::new(1.0, false);
    let mut text_15x = ScaleText::new(1.5, false);
    let mut text_075x = ScaleText::new(0.75, false);
    let available = Size::new(400.0, 400.0);

    let badge_1x = StatusBadgeView::measure_capsule(&mut text_1x, "", available).unwrap();
    let badge_15x = StatusBadgeView::measure_capsule(&mut text_15x, "", available).unwrap();
    let expected_1x_h =
        proposal::TextRole::UiCaption.style().line_height + Spacing::Tight.value() * 2.0;
    let expected_15x_h =
        proposal::TextRole::UiCaption.style().line_height * 1.5 + Spacing::Tight.value() * 2.0;
    assert!((badge_1x.height - expected_1x_h).abs() < 1e-5);
    assert!((badge_15x.height - expected_15x_h).abs() < 1e-5);
    assert!(badge_15x.height > badge_1x.height);

    let mut field_view = FieldView::default();
    let model = Field {
        label: "Label".into(),
        help: "Helper text".into(),
        error: None,
        required: false,
    };
    let frame = Rect::new(0.0, 0.0, 320.0, 240.0);
    let presentation = FieldPresentation::default();

    let layout_1x = field_view.measure_with_presentation(
        &mut text_1x,
        &model,
        frame,
        None,
        proposal::TextRole::UiBody,
        presentation,
    );
    let layout_15x = field_view.measure_with_presentation(
        &mut text_15x,
        &model,
        frame,
        None,
        proposal::TextRole::UiBody,
        presentation,
    );
    let layout_075x = field_view.measure_with_presentation(
        &mut text_075x,
        &model,
        frame,
        None,
        proposal::TextRole::UiBody,
        presentation,
    );

    assert!(layout_15x.label.size.height > layout_1x.label.size.height);
    assert!(layout_15x.message.size.height > layout_1x.message.size.height);
    assert!(layout_15x.slot.size.height > layout_1x.slot.size.height);
    let base_slot = proposal::metric("size", "size-button-md").unwrap_or(32.0);
    assert!((layout_1x.slot.size.height - base_slot).abs() < 1e-5);
    assert!((layout_15x.slot.size.height - base_slot * 1.5).abs() < 1e-5);
    assert!(layout_075x.slot.size.height >= 32.0);
}

#[test]
fn content_theme_and_host_track_reduce_transparency() {
    let light = Palette::from(Theme::LIGHT);
    let dark = Palette::from(Theme::DARK);

    let theme = ContentTheme::from(light);
    assert!(!theme.reduce_transparency());

    let reduced = theme
        .with_reduce_transparency(true)
        .with_foreground(Some(Rgba::rgb8(10, 20, 30)))
        .with_palette(dark)
        .with_surface("panel")
        .unwrap();
    assert!(reduced.reduce_transparency());
    assert_eq!(reduced.foreground(), None);
    assert_eq!(reduced.icon_foreground(), None);
    assert_eq!(reduced.palette(), dark);
    assert_eq!(reduced.surface(), "panel");

    let mut host = ContentHost::new(Content::new(ComponentId(1), TextContent::new("ok"))).unwrap();
    assert!(!host.reduce_transparency());
    assert!(!host.set_reduce_transparency(false));
    assert!(host.set_reduce_transparency(true));
    assert!(host.reduce_transparency());
    assert!(host.needs_render());
    assert!(!host.set_reduce_transparency(true));
}

#[test]
fn dialog_view_and_dialog_content_render_opaque_scrim_when_reduce_transparency_enabled() {
    let palette = Palette::from(Theme::LIGHT);
    let viewport = Rect::new(0.0, 0.0, 480.0, 320.0);

    let mut dialog_view = DialogView::default();
    dialog_view.show(1);
    let mut translucent_scene = Scene::new();
    dialog_view.render(
        &mut translucent_scene,
        &mut ScaleText::new(1.0, false),
        "Confirm",
        viewport,
        None,
        palette,
        proposal::TextRole::UiBody,
        false,
    );
    let translucent_alphas = viewport_quad_alphas(&translucent_scene, viewport);
    assert!(!translucent_alphas.is_empty());
    assert!(translucent_alphas.iter().all(|&a| a < 1.0));

    let mut opaque_scene = Scene::new();
    dialog_view.render(
        &mut opaque_scene,
        &mut ScaleText::new(1.0, true),
        "Confirm",
        viewport,
        None,
        palette,
        proposal::TextRole::UiBody,
        false,
    );
    let opaque_alphas = viewport_quad_alphas(&opaque_scene, viewport);
    assert!(!opaque_alphas.is_empty());
    assert!(opaque_alphas.iter().all(|&a| (a - 1.0).abs() < 1e-6));

    const ROOT: ComponentId = ComponentId(10);
    const DIALOG: ComponentId = ComponentId(11);
    let dialog = DialogContent::new(
        "Confirm",
        Content::new(ComponentId(12), TextContent::heading("Title")),
        Content::new(ComponentId(13), TextContent::new("Body")),
        DialogContent::actions_row(
            ComponentId(14),
            vec![Content::new(ComponentId(15), Button::new("OK"))],
        ),
    );
    let mut host = ContentHost::new(Content::new(
        ROOT,
        ModalViewportContent::new(vec![Content::new(DIALOG, dialog)]),
    ))
    .unwrap();
    host.show_dialog(DIALOG).unwrap();

    let mut host_scene_default = Scene::new();
    host.render(
        &mut host_scene_default,
        &mut ScaleText::new(1.0, false),
        viewport,
        viewport,
        palette,
    )
    .unwrap();
    let host_default_alphas = viewport_quad_alphas(&host_scene_default, viewport);
    assert!(!host_default_alphas.is_empty());
    assert!(host_default_alphas.iter().all(|&a| a < 1.0));

    assert!(host.set_reduce_transparency(true));
    let mut host_scene_reduced = Scene::new();
    host.render(
        &mut host_scene_reduced,
        &mut ScaleText::new(1.0, false),
        viewport,
        viewport,
        palette,
    )
    .unwrap();
    let host_reduced_alphas = viewport_quad_alphas(&host_scene_reduced, viewport);
    assert!(!host_reduced_alphas.is_empty());
    assert!(host_reduced_alphas.iter().all(|&a| (a - 1.0).abs() < 1e-6));
}
