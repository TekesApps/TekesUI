use std::{
    ffi::OsStr,
    ops::{Deref, DerefMut},
    rc::Rc,
    sync::OnceLock,
};
use tekes_ui_controls::{ButtonTextAlign, ButtonTextRenderer, ControlMotionContext};
use tekes_ui_macos_bridge::coretext_host::CoreTextHost;
pub(crate) use tekes_ui_macos_bridge::coretext_host::ParagraphLayoutDiagnostic;
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, proposal};

/// Shared CoreText host adapter for AppHost windows, delegating shaping,
/// glyph atlas rasterization, and composition text-service traits to [`CoreTextHost`].
pub struct Text(pub CoreTextHost, pub(crate) bool);

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Text").field(&self.0).field(&self.1).finish()
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for Text {
    type Target = CoreTextHost;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Text {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Text {
    pub fn new() -> Self {
        let diagnostic = std::env::var("TEKESUI_APPHOST_DRAW_DIAGNOSTIC").as_deref() == Ok("1");
        Self(CoreTextHost::new().with_diagnostic(diagnostic), false)
    }

    #[cfg(test)]
    pub(crate) fn reduce_transparency(&self) -> bool {
        self.1
    }

    pub fn set_reduce_transparency(&mut self, reduced: bool) {
        self.1 = reduced;
    }

    pub fn animation_requested(&self) -> bool {
        self.0.animation_requested
    }

    pub fn type_scale(&self) -> f32 {
        self.0.type_scale
    }

    pub(crate) fn paragraph_layout_diagnostic(&self) -> Option<ParagraphLayoutDiagnostic> {
        self.0.paragraph_layout_diagnostic()
    }

    #[cfg(test)]
    pub(crate) fn trimmed_advance(paragraph: &tekes_ui_text::Paragraph) -> f32 {
        tekes_ui_macos_bridge::coretext_host::trimmed_advance(paragraph)
    }
}

fn first_apple_language(raw: &str) -> Option<&str> {
    raw.trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .split(',')
        .map(|entry| entry.trim().trim_matches(['"', '\'']))
        .find(|entry| !entry.is_empty())
}

fn resolve_ui_locale_from<'a, I>(
    args: I,
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
    system_preferred: Option<&str>,
) -> String
where
    I: IntoIterator<Item = Option<&'a str>>,
{
    let mut cli_locale: Option<&str> = None;
    let mut apple_languages: Option<&str> = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let Some(arg) = arg else {
            continue;
        };
        if let Some(value) = arg
            .strip_prefix("--locale=")
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            cli_locale = Some(value);
        } else if arg == "--locale"
            && let Some(value) = iter
                .next()
                .flatten()
                .map(str::trim)
                .filter(|v| !v.is_empty())
        {
            cli_locale = Some(value);
        } else if let Some(value) = arg
            .strip_prefix("-AppleLanguages=")
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            apple_languages = Some(value);
        } else if arg == "-AppleLanguages"
            && let Some(value) = iter
                .next()
                .flatten()
                .map(str::trim)
                .filter(|v| !v.is_empty())
        {
            apple_languages = Some(value);
        }
    }
    if let Some(tag) = cli_locale.or_else(|| apple_languages.and_then(first_apple_language)) {
        return tag.to_owned();
    }
    for candidate in [lc_all, lc_messages, lang] {
        if let Some(value) = candidate.map(str::trim).filter(|v| !v.is_empty()) {
            return value.to_owned();
        }
    }
    if let Some(preferred) = system_preferred.map(str::trim).filter(|v| !v.is_empty()) {
        return preferred.to_owned();
    }
    "en".to_owned()
}

fn host_ui_locale() -> &'static str {
    static HOST_UI_LOCALE: OnceLock<String> = OnceLock::new();
    HOST_UI_LOCALE.get_or_init(|| {
        let args = std::env::args_os().collect::<Vec<_>>();
        let lc_all = std::env::var_os("LC_ALL");
        let lc_messages = std::env::var_os("LC_MESSAGES");
        let lang = std::env::var_os("LANG");
        let system_preferred = tekes_ui_platform_macos::preferred_ui_language();
        resolve_ui_locale_from(
            args.iter().map(|arg| arg.to_str()),
            lc_all.as_deref().and_then(OsStr::to_str),
            lc_messages.as_deref().and_then(OsStr::to_str),
            lang.as_deref().and_then(OsStr::to_str),
            system_preferred.as_deref(),
        )
    })
}

impl ButtonTextRenderer for Text {
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        Some(self)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.0.motion_context()
    }
    fn reduce_transparency(&self) -> bool {
        self.1
    }
    fn request_animation_frame(&mut self) {
        self.0.request_animation_frame();
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.0.resolved_font_size(role)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        self.0.measure(text, role, width)
    }
    fn first_line_height(&mut self, text: &str, role: proposal::TextRole, width: f32) -> f32 {
        self.0.first_line_height(text, role, width)
    }
    fn backing_scale(&self) -> f32 {
        self.0.backing_scale()
    }
    fn ui_locale(&self) -> Option<&str> {
        self.0.ui_locale().or_else(|| Some(host_ui_locale()))
    }
    fn draw(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        r: Rect,
        align: ButtonTextAlign,
        color: Rgba,
    ) {
        self.0.draw(scene, text, role, r, align, color);
    }
}

impl tekes_ui_controls::TextSurfaceTextRenderer for Text {
    fn push_visible(
        &mut self,
        scene: &mut Scene,
        paragraph: &tekes_ui_text::Paragraph,
        origin: Point,
        color: Rgba,
        clip: Rect,
    ) {
        self.0.push_visible(scene, paragraph, origin, color, clip);
    }
}

impl tekes_ui_controls::TextSurfaceHost for Text {
    /// Use a second face inside the same wrapped paragraph. Ranges are local
    /// UTF-16 grapheme boundaries. Single-face hosts retain base typography.
    fn shape_styled_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        alternate: &tekes_ui_text::TextStyle,
        spans: &[std::ops::Range<usize>],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.0
            .shape_styled_runs(text, style, alternate, spans, minimum_line_height, width)
    }

    fn shape_styled_span_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        spans: &[(std::ops::Range<usize>, tekes_ui_text::TextStyle)],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.0
            .shape_styled_span_runs(text, style, spans, minimum_line_height, width)
    }

    fn shape_styled_surface(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.0
            .shape_styled_surface(text, style, minimum_line_height, width)
    }
    fn shape_system_text_with_weight(
        &mut self,
        value: &str,
        final_logical_point_size: f32,
        weight: u16,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.0
            .shape_system_text_with_weight(value, final_logical_point_size, weight, width)
    }
    fn shape_system_text(
        &mut self,
        value: &str,
        final_logical_point_size: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.0
            .shape_system_text(value, final_logical_point_size, width)
    }
    fn shape_label(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
    ) -> Option<std::rc::Rc<tekes_ui_text::LabelLayout>> {
        self.0.shape_label(value, role, width, options)
    }
    fn shape_label_with_typography(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
        typography: tekes_ui_text::TypographyOptions,
    ) -> Option<std::rc::Rc<tekes_ui_text::LabelLayout>> {
        self.0
            .shape_label_with_typography(value, role, width, options, typography)
    }
    fn shape_semantic_label(
        &mut self,
        value: &tekes_ui_text::SemanticLabel,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
    ) -> Option<std::rc::Rc<tekes_ui_text::LabelLayout>> {
        self.0.shape_semantic_label(value, role, width, options)
    }
    fn type_scale(&self) -> f32 {
        self.0.type_scale()
    }
    fn caret_visible(&self) -> bool {
        self.0.caret_visible()
    }
    fn shape_surface(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
        self.0.shape_surface(value, role, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use tekes_ui_controls::{composition::*, layout_view::IconRenderer};
    use tekes_ui_scene::GlyphAtlas;
    use tekes_ui_text::{
        ShapeOptions, Shaper, TextStyle,
        coretext::{CoreTextFonts, CoreTextRasterizer, CoreTextShaper},
        push_paragraph,
    };
    use tekes_ui_tokens::Theme;

    #[test]
    fn styled_markdown_keeps_inline_fonts_links_and_decorations_on_the_same_lines() {
        use tekes_ui_scene::Primitive;
        use tekes_ui_tokens::Palette;
        let mut host = Text::new();
        let mut d = MarkdownDecorations {
            quote_leading_indent: 18.5,
            code_header_leading_inset: 9.5,
            list_indent_step: 24.5,
            rule_thickness: 2.5,
            increase_contrast_alpha_boost: 2.,
            ..Default::default()
        };
        let profile = MarkdownProfile::default();
        set_markdown_profile_with_decorations(profile.clone(), d.clone());
        let doc = RichDocument::from_styled_markdown(
            "> 中 `inline` [link](a)\n---\n- top\n  1. nested\n```rs\n// hello\n```\n| 名 | 值 |\n| --- | --- |\n| 中文 | [cell](b) |",
        );
        let mut reader = RichContent::new("styled", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let frame = Rect::new(0., 0., 480., 640.);
        reader.arrange(&mut host, frame, frame);
        let geometry = reader.block_geometry();
        assert_eq!(geometry.len(), 8);
        let layout = reader.semantic_text_layout().unwrap();
        let caret = |index| layout.carets.iter().find(|(i, _)| *i == index).unwrap().1;
        let x = |i: usize| caret(geometry[i].display.start).min_x() - geometry[i].frame.min_x();
        assert!((x(0) - 18.5).abs() < 0.01);
        assert!((x(4) - 9.5).abs() < 0.01);
        assert!((geometry[1].frame.size.height - 2.5).abs() < 0.01);
        assert!((geometry[5].frame.min_y() - geometry[4].frame.max_y() - 2.).abs() < 0.01);
        let body_x = |i: usize, n: usize| caret(geometry[i].display.start + n).min_x();
        assert!((body_x(3, 3) - body_x(2, 2) - 24.5).abs() < 0.01);
        let surface = reader.text_surface().unwrap();
        let paragraph = surface.paragraph().unwrap();
        assert!(paragraph.lines[0].runs.iter().any(|r| {
            paragraph
                .font(r.font)
                .unwrap()
                .post_script_name
                .starts_with("Menlo")
        }));
        for link in reader.document().links() {
            let start = link.display().start;
            let rect = caret(start);
            assert_eq!(surface.hit(rect.center()), Some(start));
            if link.target() == "b" {
                assert!(rect.min_x() > frame.center().x);
            }
        }
        for (theme, alpha) in [(Theme::LIGHT, 0.11), (Theme::DARK_INCREASED, 0.18)] {
            let mut scene = Scene::new();
            reader.paint(
                &mut scene,
                &mut host,
                frame,
                frame,
                Palette::from(theme).into(),
            );
            assert!(scene.primitives().iter().any(|p| matches!(p,Primitive::Quad(q) if (q.fill.a-alpha).abs()<0.0001 && q.rect.min_y()<geometry[0].frame.max_y())));
            assert!(
                scene
                    .primitives()
                    .iter()
                    .any(|p| matches!(p,Primitive::Quad(q) if q.rect==geometry[1].frame))
            );
        }
        d.quote_leading_indent = 32.;
        set_markdown_profile_with_decorations(profile, d);
        let narrow = Rect::new(0., 0., 88., 640.);
        reader.arrange(&mut host, narrow, narrow);
        let wrapped = reader.semantic_text_layout().unwrap();
        assert!(wrapped.lines.len() > layout.lines.len());
        assert!(
            (wrapped.carets[0].1.min_x() - reader.block_geometry()[0].frame.min_x() - 32.).abs()
                < 0.01
        );
        set_markdown_style(MarkdownStyle::default());
    }

    #[test]
    fn markdown_profile_zoom_reflow_and_paint_share_coretext_geometry() {
        use tekes_ui_scene::Primitive;
        use tekes_ui_tokens::Palette;
        let mut text = Text::new();
        text.set_body_size(proposal::TextRole::UiBody.style().size * 1.5);
        text.begin_frame(std::time::Duration::ZERO, false);
        let mut profile = MarkdownProfile::default();
        profile.headings[0].size = 20.5;
        profile.headings[0].below = 6.25;
        profile.body.above = 9.5;
        profile.body.ink = MarkdownInk::Custom(MarkdownColor {
            light: [0.1, 0.2, 0.3, 1.],
            dark: [0.6, 0.7, 0.8, 1.],
        });
        profile.code_inset_horizontal = 7.25;
        profile.code_inset_vertical = 5.5;
        profile.code_corner_radius = 3.25;
        set_markdown_profile(profile.clone());
        let doc = RichDocument::from_markdown("# 标题 Title\n\nBody\n\n```\ncode\n```");
        let code_start = doc.blocks()[2].display().start;
        let mut reader = RichContent::new("markdown", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let frame = Rect::new(0., 0., 480., 400.);
        reader.arrange(&mut text, frame, frame);
        let blocks = reader.block_geometry();
        let surface = reader.text_surface().unwrap();
        let paragraph = surface.paragraph().unwrap().clone();
        assert!(
            paragraph
                .fonts
                .iter()
                .any(|f| (f.size - 30.75).abs() < 0.01)
        );
        assert!(
            paragraph
                .fonts
                .iter()
                .any(|f| f.post_script_name.starts_with("Menlo"))
        );
        assert!((blocks[1].frame.min_y() - blocks[0].frame.max_y() - 14.25).abs() < 0.01);
        let layout = reader.semantic_text_layout().unwrap();
        let caret = layout
            .carets
            .iter()
            .find(|(i, _)| *i == code_start)
            .unwrap()
            .1;
        assert!((caret.min_x() - blocks[2].frame.min_x() - 10.875).abs() < 0.01);
        assert!((caret.min_y() - blocks[2].frame.min_y() - 8.25).abs() < 0.01);
        assert_eq!(surface.hit(caret.center()), Some(code_start));
        for (theme, ink, fill) in [
            (
                Theme::LIGHT,
                Rgba::new(0.1, 0.2, 0.3, 1.),
                Rgba::new(0.47, 0.49, 0.53, 0.07),
            ),
            (
                Theme::DARK,
                Rgba::new(0.6, 0.7, 0.8, 1.),
                Rgba::new(1., 1., 1., 0.045),
            ),
        ] {
            let mut scene = Scene::new();
            reader.paint(
                &mut scene,
                &mut text,
                frame,
                frame,
                Palette::from(theme).into(),
            );
            assert!(
                scene
                    .primitives()
                    .iter()
                    .any(|p| matches!(p,Primitive::Glyphs(run) if run.color==ink))
            );
            assert!(scene.primitives().iter().any(
                |p| matches!(p,Primitive::Quad(q) if q.fill==fill && q.rect==blocks[2].frame)
            ));
        }
        profile.body.line_height_multiple = 2.5;
        set_markdown_profile(profile);
        reader.arrange(&mut text, frame, frame);
        let updated = reader.block_geometry();
        assert!((updated[1].frame.size.height - 52.5).abs() < 0.01);
        assert!(updated[2].frame.min_y() > blocks[2].frame.min_y());
        set_markdown_style(MarkdownStyle::default());
        reader.arrange(&mut text, frame, frame);
        assert!(reader.block_geometry()[1].frame.size.height < 52.5);
    }

    #[test]
    fn final_system_size_shapes_real_digits_without_role_minimum_or_double_scale() {
        use tekes_ui_controls::{TextSurfaceHost, TextSurfaceTextRenderer};
        let mut text = Text::new();
        for scale in [1., 1.5] {
            text.set_body_size(proposal::TextRole::UiBody.style().size * scale);
            let large = text.shape_system_text("8", 64., None).unwrap();
            let small = text.shape_system_text("8", 12., None).unwrap();
            assert!((large.fonts[0].size - 64.).abs() < 1e-6);
            assert!((small.fonts[0].size - 12.).abs() < 1e-6);
            assert!(small.width < large.width && small.height < large.height);
            let mut scene = Scene::new();
            text.push_visible(
                &mut scene,
                &large,
                Point::new(0., 0.),
                Rgba::rgb8(0, 0, 0),
                Rect::new(0., 0., 200., 200.),
            );
            assert!(
                !scene.primitives().is_empty(),
                "same host font registry and atlas must rasterize its shaped digit"
            );
        }
    }

    #[test]
    fn calibration_final_style_preserves_layout_across_font_registries_and_ui_scale() {
        use tekes_ui_controls::{TextSurfaceHost, TextSurfaceTextRenderer};
        let mut text = Text::new();
        text.shaper.shape(
            "already registered mono",
            &TextStyle::named("Menlo", 19.),
            &ShapeOptions::default(),
        );
        text.set_body_size(proposal::TextRole::UiBody.style().size * 1.5);
        let raw = include_str!("../../../fixtures/text/mixed-cjk-latin.txt");
        let mut independent = CoreTextShaper::new(CoreTextFonts::new());
        for weight in [400, 600] {
            let actual = text
                .shape_system_text_with_weight(raw, 14., weight, Some(320.))
                .unwrap();
            let expected = independent.shape(
                raw,
                &TextStyle::system(14.).with_weight(weight),
                &ShapeOptions::with_width(320.),
            );
            assert_eq!(actual.height, expected.height);
            assert_eq!(actual.default_line_height, expected.default_line_height);
            assert_eq!(actual.lines.len(), expected.lines.len());
            for (a, b) in actual.lines.iter().zip(&expected.lines) {
                assert_eq!(a.utf16, b.utf16);
                assert_eq!((a.top, a.height, a.width), (b.top, b.height, b.width));
                for (ar, br) in a.runs.iter().zip(&b.runs) {
                    let af = actual.font(ar.font).unwrap();
                    let bf = expected.font(br.font).unwrap();
                    assert_eq!(
                        (&af.post_script_name, af.size),
                        (&bf.post_script_name, bf.size)
                    );
                    assert_eq!(ar.glyphs, br.glyphs);
                }
            }
            let whole_lines = |p: &tekes_ui_text::Paragraph| {
                p.lines
                    .iter()
                    .take_while(|line| line.top + line.height <= 170.)
                    .count()
            };
            assert_eq!(whole_lines(&actual), whole_lines(&expected));
            let mut scene = Scene::new();
            text.push_visible(
                &mut scene,
                &actual,
                Point::new(0., 0.),
                Rgba::gray(0.),
                Rect::new(0., 0., 320., 170.),
            );
            assert!(
                !scene.primitives().is_empty(),
                "visible text must rasterize with its own font registry"
            );
        }
        let regular = text
            .shape_system_text_with_weight("MMMM WWWW", 14., 400, None)
            .unwrap();
        let semibold = text
            .shape_system_text_with_weight("MMMM WWWW", 14., 600, None)
            .unwrap();
        assert_ne!(
            regular.width, semibold.width,
            "requested weight must affect actual shaping"
        );
    }

    #[test]
    #[ignore = "requires the registered GPU acceptance lane"]
    fn actual_window_text_survives_measurement_atlas_switch_on_shared_renderer() {
        let mut renderer = tekes_ui_render::Renderer::new_headless().unwrap();
        let mut text = Text::new();
        let mut host = ContentHost::new(Content::new(
            ComponentId(1),
            TextContent::new("AppHost window — 文本恢复，office ffi 😀"),
        ))
        .unwrap();
        let window_pixels =
            |renderer: &mut tekes_ui_render::Renderer, text: &mut Text, host: &mut ContentHost| {
                text.begin_frame(std::time::Duration::ZERO, false);
                let frame = Rect::new(0., 0., 600., 200.);
                let mut scene = Scene::new();
                host.render(&mut scene, text, frame, frame, Theme::LIGHT.into())
                    .unwrap();
                renderer
                    .render_to_rgba8(&scene, &mut text.atlas, (600, 200), 1., Rgba::gray(1.))
                    .unwrap()
            };
        let before = window_pixels(&mut renderer, &mut text, &mut host);
        assert!(before.chunks_exact(4).any(|p| p[0] < 200));
        let fonts = CoreTextFonts::new();
        let mut measurement = CoreTextShaper::new(fonts.clone());
        let mut raster = CoreTextRasterizer::new(fonts);
        let paragraph = measurement.shape(
            include_str!("../../../fixtures/text/mixed-cjk-latin.txt"),
            &TextStyle::system(14.),
            &ShapeOptions::with_width(320.),
        );
        let mut atlas = GlyphAtlas::default();
        atlas.begin_frame();
        let mut scene = Scene::new();
        push_paragraph(
            &mut scene,
            &mut atlas,
            &mut raster,
            &paragraph,
            Point::new(0., 0.),
            1.,
            Rgba::gray(0.),
        );
        renderer
            .render_to_rgba8(
                &scene,
                &mut atlas,
                (320, paragraph.height.ceil() as u32),
                1.,
                Rgba::gray(1.),
            )
            .unwrap();
        assert_eq!(window_pixels(&mut renderer, &mut text, &mut host), before);
    }

    #[test]
    fn actual_apphost_text_respects_code_family_and_ui_glyph_widths() {
        use tekes_ui_controls::TextSurfaceHost;
        use tekes_ui_text::{LabelSourceVersion, SemanticLabel};
        let mut text = Text::new();
        let semantic = SemanticLabel::new(
            LabelSourceVersion {
                source: 1,
                revision: 1,
            },
            "iiiiWWWW",
            vec![],
        )
        .unwrap();
        for scale in [1., 1.5] {
            text.set_body_size(proposal::TextRole::UiBody.style().size * scale);
            for role in [proposal::TextRole::Code, proposal::TextRole::UiBody] {
                let (narrow, narrow_width) = text.paragraph_layout("iiii", role, f32::INFINITY);
                let (wide, wide_width) = text.paragraph_layout("WWWW", role, f32::INFINITY);
                let family = &narrow.fonts[0].post_script_name;
                assert_eq!(family.contains("Menlo"), role == proposal::TextRole::Code);
                assert_eq!(&wide.fonts[0].post_script_name, family);
                assert!(narrow_width > 0. && wide_width > 0.);
                assert!(!narrow.lines[0].runs[0].glyphs.is_empty());
                if role == proposal::TextRole::Code {
                    assert!(
                        (narrow_width - wide_width).abs() < 1. / 64.,
                        "equal character counts keep equal mono advances"
                    );
                } else {
                    assert!(
                        wide_width - narrow_width > 1.,
                        "ordinary UI text retains proportional glyph advances"
                    );
                }
                let label = text
                    .shape_label("iiiiWWWW", role, 400., Default::default())
                    .unwrap();
                let styled = text
                    .shape_semantic_label(&semantic, role, 400., Default::default())
                    .unwrap();
                let surface = text.shape_surface("iiiiWWWW", role, Some(400.));
                for paragraph in [label.paragraph(), styled.paragraph(), surface.as_ref()] {
                    assert_eq!(
                        &paragraph.fonts[0].post_script_name, family,
                        "every original text entry point consumes the role family"
                    );
                    assert!(
                        (paragraph.fonts[0].size - f64::from(role.style().size * scale)).abs()
                            < 1e-6
                    );
                }
            }
        }
    }

    #[derive(Default)]
    struct Icons(Vec<String>);
    impl IconRenderer for Icons {
        fn prepare_icon(
            &mut self,
            name: &str,
            _: f32,
            _: f32,
            _: Rgba,
        ) -> Result<IconImage, IconRenderError> {
            assert!(tekes_ui_icons::Glyph::named(name).is_some());
            self.0.push(name.into());
            Ok(IconImage::new(tekes_ui_scene::ImageId(99), Rc::new(())))
        }
        fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {
            panic!("original Content must prepare its icon resource");
        }
    }
    #[test]
    fn frame_memo_repaints_current_scene_and_expires_on_frame_or_font_change() {
        let source = "A shared paragraph keeps reading stable while a narrow document changes its position and color. 中文と日本語も保持します。";
        let role = proposal::TextRole::UiBody;
        let mut text = Text::new();
        text.paragraph_diagnostic = Some(ParagraphLayoutDiagnostic::default());
        // Legacy/direct callers without begin_frame never retain arbitrary keys.
        for width in [180., 181., 182.] {
            text.measure(source, role, width);
        }
        assert!(!text.has_frame_paragraphs());
        text.begin_frame(std::time::Duration::ZERO, false);
        let (original, _) = text.paragraph_layout(source, role, 180.);
        text.measure(source, role, 180.);
        text.first_line_height(source, role, 180.);
        for (scale, frame, color, align) in [
            (
                1.,
                Rect::new(12.25, 14.75, 180., 320.),
                Rgba::gray(0.),
                ButtonTextAlign::Leading,
            ),
            (
                2.,
                Rect::new(54.5, 28.25, 180., 340.),
                Rgba::new(0.2, 0.4, 0.8, 1.),
                ButtonTextAlign::Center,
            ),
        ] {
            text.scale = scale;
            let mut expected = Scene::new();
            expected.push_clip(frame);
            let x = if align == ButtonTextAlign::Center {
                frame.min_x() + (frame.size.width - Text::trimmed_advance(&original)) * 0.5
            } else {
                frame.min_x()
            };
            let y = frame.min_y() + (frame.size.height - original.height as f32) * 0.5;
            push_paragraph(
                &mut expected,
                &mut text.0.atlas,
                &mut text.0.raster,
                &original,
                Point::new(x.round(), y.round()),
                scale,
                color,
            );
            expected.pop_clip();
            let mut actual = Scene::new();
            text.draw(&mut actual, source, role, frame, align, color);
            assert_eq!(
                actual, expected,
                "memo must never retain a Scene, position, color, clip or raster scale"
            );
        }
        let stats = text.paragraph_layout_diagnostic().unwrap();
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.prepare_count, 1);
        assert_eq!(stats.hits, 4);
        let (resized, _) = text.paragraph_layout(source, role, 90.);
        assert!(resized.height > original.height);
        let (edited, _) = text.paragraph_layout("A changed paragraph", role, 180.);
        assert_ne!(edited.as_ref(), original.as_ref());
        let (heading, _) = text.paragraph_layout(source, proposal::TextRole::UiHeading, 180.);
        assert!(!Rc::ptr_eq(&heading, &original));
        assert!(text.set_body_size(20.));
        assert_eq!(text.frame_paragraph_count(), Some(0));
        let (larger, _) = text.paragraph_layout(source, role, 180.);
        assert!(larger.height > original.height);
        text.begin_frame(std::time::Duration::from_millis(1), false);
        assert_eq!(text.frame_paragraph_count(), Some(1));
        let (next_frame, _) = text.paragraph_layout(source, role, 180.);
        assert!(Rc::ptr_eq(&larger, &next_frame));
        assert_eq!(larger, next_frame);
        let next_stats = text.paragraph_layout_diagnostic().unwrap();
        assert_eq!(next_stats.misses, 0);
        assert_eq!(next_stats.hits, 1);
    }
    #[test]
    fn actual_scroll_stack_measure_and_paint_reuse_frame_layout_without_stale_reflow() {
        let mut text = Text::new();
        text.paragraph_diagnostic = Some(ParagraphLayoutDiagnostic::default());
        text.begin_frame(std::time::Duration::ZERO, false);
        let mut host = ContentHost::new(Content::new(ComponentId(1), ScrollContent::new(
            tekes_ui_controls::ScrollArea::default(), Content::new(ComponentId(2), StackContent::vertical(8., vec![
                Content::new(ComponentId(3), TextContent::new("A long document paragraph wraps across many lines while the reader makes the window narrower. 中文と日本語も同じ本文に表示します。")),
                Content::new(ComponentId(4), TextContent::new("Another paragraph remains below the first.")),
            ]))))).unwrap();
        let frame = Rect::new(10., 20., 180., 160.);
        let mut first = Scene::new();
        host.render(&mut first, &mut text, frame, frame, Theme::LIGHT.into())
            .unwrap();
        let wide_height = host.get(ComponentId(3)).unwrap().frame().size.height;
        let stats = text.paragraph_layout_diagnostic().unwrap();
        assert!(
            stats.hits > 0,
            "original Scroll/Stack measure/arrange/paint must reach the same layout more than once"
        );
        assert_eq!(stats.requests, stats.hits + stats.misses);
        assert_eq!(stats.prepare_count, stats.misses);
        assert_eq!(stats.natural_count, stats.misses);
        assert_eq!(stats.unique_entries as u64, stats.misses);
        let mut repeated = Scene::new();
        host.render(&mut repeated, &mut text, frame, frame, Theme::LIGHT.into())
            .unwrap();
        assert_eq!(first, repeated);
        let narrow = Rect::new(10., 20., 120., 160.);
        let mut resized = Scene::new();
        host.render(&mut resized, &mut text, narrow, narrow, Theme::LIGHT.into())
            .unwrap();
        assert!(host.get(ComponentId(3)).unwrap().frame().size.height > wide_height);
        text.begin_frame(std::time::Duration::ZERO, false);
        let mut rebuilt = Scene::new();
        host.render(&mut rebuilt, &mut text, narrow, narrow, Theme::LIGHT.into())
            .unwrap();
        assert_eq!(
            resized, rebuilt,
            "new frame rebuilds layout with unchanged actual output"
        );
    }
    #[test]
    fn one_prepared_paragraph_matches_original_shape_entry_for_lines_glyphs_and_draw() {
        let mut text = Text::new();
        text.begin_frame(std::time::Duration::ZERO, false);
        for source in [
            "A quieter workspace keeps reading calm while the window becomes narrower.   ",
            "中文与日本語の段落。改行しても文字と余白を保持します。\n次の行 🧑🏽‍💻 fi ffi a\u{301}",
            "العربية עברית reading 123 with mixed directions and a final line.\n",
        ] {
            for body_size in [proposal::TextRole::UiBody.style().size, 20.] {
                text.set_body_size(body_size);
                let role = proposal::TextRole::UiBody;
                let metrics = role.style();
                let style =
                    TextStyle::system(metrics.size * text.type_scale).with_weight(metrics.weight);
                for width in [f32::INFINITY, 700., 333.3333, 180., 1., 0., -1.] {
                    // Reference the previous production entry: each shape owns
                    // its prepare, with the original width decision unchanged.
                    let natural = text.shaper.shape(source, &style, &ShapeOptions::default());
                    let intrinsic = Text::trimmed_advance(&natural);
                    let (reference, slot) =
                        if !width.is_finite() || intrinsic <= width.max(0.) + 1. / 64. {
                            (natural, intrinsic)
                        } else {
                            let slot = width.max(1.);
                            (
                                text.shaper.shape(
                                    source,
                                    &style,
                                    &ShapeOptions::with_width(f64::from(slot)),
                                ),
                                slot,
                            )
                        };
                    let (actual, actual_slot) = text.paragraph_layout(source, role, width);
                    assert_eq!(actual_slot, slot);
                    // Includes line and glyph identity, UTF ranges, native
                    // advances, baselines, carets and complete paragraph geometry.
                    assert_eq!(
                        actual.as_ref(),
                        &reference,
                        "width={width} body_size={body_size} text={source:?}"
                    );
                    if width.is_finite() && width > 0. {
                        let frame = Rect::new(12.25, 14.75, width, reference.height as f32 + 20.);
                        let mut expected_scene = Scene::new();
                        expected_scene.push_clip(frame);
                        push_paragraph(
                            &mut expected_scene,
                            &mut text.0.atlas,
                            &mut text.0.raster,
                            &reference,
                            Point::new(frame.min_x().round(), (frame.min_y() + 10.).round()),
                            text.0.scale,
                            Rgba::gray(0.),
                        );
                        expected_scene.pop_clip();
                        let mut actual_scene = Scene::new();
                        text.draw(
                            &mut actual_scene,
                            source,
                            role,
                            frame,
                            ButtonTextAlign::Leading,
                            Rgba::gray(0.),
                        );
                        assert_eq!(
                            actual_scene, expected_scene,
                            "draw width={width} body_size={body_size}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn display_intrinsic_and_centering_exclude_trailing_blanks_but_native_advances_do_not() {
        let mut text = Text::new();
        let role = proposal::TextRole::UiBody;
        assert_eq!(
            text.measure("A", role, 200.),
            text.measure("A    ", role, 200.)
        );
        let (native, slot) = text.paragraph_layout("A    ", role, 200.);
        assert!(native.width > f64::from(slot));
        assert_eq!(slot, Text::trimmed_advance(&native));
        let frame = Rect::new(0., 0., 200., 40.);
        let mut origins = Vec::new();
        for value in ["A", "A    "] {
            let mut scene = Scene::new();
            text.draw(
                &mut scene,
                value,
                role,
                frame,
                ButtonTextAlign::Center,
                Rgba::gray(0.),
            );
            origins.push(
                scene
                    .primitives()
                    .iter()
                    .find_map(|primitive| {
                        if let tekes_ui_scene::Primitive::Glyphs(run) = primitive {
                            run.glyphs.first().map(|glyph| glyph.origin.x)
                        } else {
                            None
                        }
                    })
                    .unwrap(),
            );
        }
        assert_eq!(origins[0], origins[1]);
    }
    #[test]
    fn actual_apphost_text_reflows_at_finite_width_with_matching_first_line_and_draw() {
        let mut text = Text::new();
        text.begin_frame(std::time::Duration::ZERO, false);
        let source = "Readable paragraphs keep their normal type size while the available document width changes. 中文内容也应随实际窗口宽度自然换行，不能被当成一行裁掉。";
        let role = proposal::TextRole::UiBody;
        let original_size = text.resolved_font_size(role);
        let wide = text.measure(source, role, 900.);
        let narrow = text.measure(source, role, 180.);
        assert!(narrow.height > wide.height);
        let (diagnostic, _) = text.paragraph_layout(source, role, 180.);
        for line in &diagnostic.lines {
            let mut ink: Option<(f64, f64)> = None;
            for run in &line.runs {
                for glyph in &run.glyphs {
                    use tekes_ui_text::Rasterizer;
                    if let Some(bitmap) = text.raster.rasterize(run.font, glyph.id, 2.) {
                        for (index, pixel) in bitmap.pixels.chunks_exact(4).enumerate() {
                            if pixel[3] != 0 {
                                let x = (index % bitmap.width as usize) as f64;
                                let left = glyph.x + (f64::from(bitmap.left) + x) / 2.;
                                let right = left + 0.5;
                                ink =
                                    Some(ink.map_or((left, right), |(a, b)| {
                                        (a.min(left), b.max(right))
                                    }));
                            }
                        }
                    }
                }
            }
            assert!(
                line.width_trimmed <= 180. + 1. / 64.,
                "trimmed advance exceeds requested slot: {line:?}"
            );
            assert!(
                ink.is_none_or(|(_, right)| right <= 180. + 1. / 64.),
                "raster ink exceeds requested slot: {ink:?}"
            );
            eprintln!(
                "APPHOST_TEXT_LINE index={} utf16={:?} bytes={:?} advance={} trimmed_advance={} raster_ink_2x={:?} text={:?}",
                line.index,
                line.utf16,
                line.bytes,
                line.width,
                line.width_trimmed,
                ink,
                &source[line.bytes.clone()]
            );
        }
        assert!(
            narrow.width <= 180. + 1. / 64.,
            "measured={narrow:?} raw_paragraph_width={} lines={:?}",
            diagnostic.width,
            diagnostic
                .lines
                .iter()
                .map(|line| (line.width, line.width_trimmed, line.bytes.clone()))
                .collect::<Vec<_>>()
        );
        assert_eq!(text.resolved_font_size(role), original_size);
        let (paragraph, slot) = text.paragraph_layout(source, role, 180.);
        assert!(paragraph.lines.len() > 1);
        assert_eq!(
            text.first_line_height(source, role, 180.),
            paragraph.lines[0].height as f32
        );
        assert_eq!(narrow, Size::new(slot, paragraph.height as f32));
        assert_eq!(slot, 180.);
        assert_eq!(
            paragraph.width,
            paragraph
                .lines
                .iter()
                .map(|line| line.width)
                .fold(0., f64::max),
            "native advance metadata remains intact"
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(1),
            StackContent::vertical(
                8.,
                vec![
                    Content::new(ComponentId(2), TextContent::new(source)),
                    Content::new(ComponentId(3), TextContent::new("Next paragraph")),
                ],
            ),
        ))
        .unwrap();
        let frame = Rect::new(0., 0., 180., 400.);
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
        let actual = host.get(ComponentId(2)).unwrap().frame();
        assert_eq!(
            actual.size, narrow,
            "leading Stack passes the same measured wrap width to draw"
        );
        assert_eq!(
            host.get(ComponentId(3)).unwrap().frame().min_y(),
            actual.max_y() + 8.
        );
        let mut scene = Scene::new();
        text.draw(
            &mut scene,
            source,
            role,
            Rect::new(0., 0., 180., narrow.height),
            ButtonTextAlign::Leading,
            Rgba::gray(0.),
        );
        assert!(!scene.primitives().is_empty());
        assert!(text.set_body_size(original_size * 1.25));
        assert!(text.measure(source, role, 180.).height > narrow.height);
    }
    #[test]
    fn actual_apphost_text_and_icon_service_render_original_disclosure_and_toolbar_slots() {
        let disclosure = Content::new(
            ComponentId(7002),
            DisclosureContent::new(
                ComponentId(7003),
                Content::new(ComponentId(7004), TextContent::new("Document properties")),
                Content::new(
                    ComponentId(100),
                    TextFieldContent::new("Title", "A real document"),
                ),
                true,
            ),
        );
        let toolbar = Content::new(
            ComponentId(7100),
            ToolbarContent::new(vec![Content::new(
                ComponentId(7101),
                ToolbarGroup::new(
                    ToolbarPlacement::PrimaryAction,
                    vec![Content::new(
                        ComponentId(7102),
                        Button::new(Content::new(
                            ComponentId(7103),
                            IconContent::new("tekes-settings").unwrap(),
                        ))
                        .with_accessible_name("Settings"),
                    )],
                ),
            )]),
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(7200),
            StackContent::vertical(12., vec![disclosure, toolbar]),
        ))
        .unwrap();
        let mut text = Text::new();
        text.begin_frame(std::time::Duration::ZERO, false);
        let frame = Rect::new(16., 16., 360., 420.);
        assert!(matches!(
            host.render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Theme::LIGHT.into()
            ),
            Err(CompositionError::MissingIconServices(_))
        ));
        let mut icons = Icons::default();
        let mut scene = Scene::new();
        host.render(
            &mut scene,
            &mut WithIconRenderer::new(&mut text, &mut icons),
            frame,
            frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(icons.0.iter().any(|name| name == "tekes-settings"));
        assert!(
            icons.0.len() >= 2,
            "Disclosure and Toolbar both consume the original icon service"
        );
        assert!(
            scene
                .primitives()
                .iter()
                .any(|primitive| matches!(primitive, tekes_ui_scene::Primitive::Image(_)))
        );
        assert!(
            host.semantics()
                .iter()
                .any(|node| node.id == ComponentId(7003) && node.semantics.expanded == Some(true))
        );
    }

    #[test]
    fn host_ui_locale_prefers_cli_apple_languages_env_and_system_fallback() {
        assert_eq!(
            resolve_ui_locale_from([], None, None, None, Some("zh-Hans-CN")),
            "zh-Hans-CN"
        );
        assert_eq!(resolve_ui_locale_from([], None, None, None, None), "en");
        assert_eq!(
            resolve_ui_locale_from([], None, None, Some("en_US.UTF-8"), Some("zh-Hans-CN")),
            "en_US.UTF-8"
        );
        assert_eq!(
            resolve_ui_locale_from(
                [],
                None,
                Some("zh_CN.UTF-8"),
                Some("en_US.UTF-8"),
                Some("en-US"),
            ),
            "zh_CN.UTF-8"
        );
        assert_eq!(
            resolve_ui_locale_from(
                [],
                Some("C"),
                Some("zh_CN.UTF-8"),
                Some("zh_CN.UTF-8"),
                Some("zh-Hans-CN"),
            ),
            "C"
        );
        assert_eq!(
            resolve_ui_locale_from(
                [
                    Some("app"),
                    None,
                    Some("-AppleLanguages"),
                    Some("(zh-Hans, en-US)")
                ],
                Some("en_US.UTF-8"),
                None,
                None,
                Some("en-US"),
            ),
            "zh-Hans"
        );
        assert_eq!(
            resolve_ui_locale_from(
                [
                    Some("app"),
                    Some("-AppleLanguages"),
                    Some("(zh-Hans)"),
                    Some("--locale=en_US.UTF-8"),
                ],
                Some("zh_CN.UTF-8"),
                None,
                None,
                Some("zh-Hans-CN"),
            ),
            "en_US.UTF-8"
        );
        assert_eq!(
            resolve_ui_locale_from(
                [
                    Some("app"),
                    Some("--locale"),
                    None,
                    Some("-AppleLanguages"),
                    Some("()")
                ],
                None,
                None,
                None,
                Some("zh-Hans-CN"),
            ),
            "zh-Hans-CN"
        );
    }
}
